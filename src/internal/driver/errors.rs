//! The driver's `Error` and `ErrorKind`.

// The constructors come into use with the driver; until then only the tests
// reach them, through `test-seams`.
#![cfg_attr(
    not(feature = "test-seams"),
    expect(dead_code, reason = "used by the driver from the next phase on")
)]

use std::error::Error as StdError;
use std::fmt;
use std::sync::Arc;

/// A boxed error from librdkafka or the context. The driver names nothing of
/// the public API, so it does not use the crate's `BoxError`.
type BoxError = Box<dyn StdError + Send + Sync + 'static>;

/// What went wrong in the driver: Go's `ErrClosed`, `ErrTopicNotFound` and
/// `ErrNotAssigned`. Ask an [`Error`] with [`is`](Error::is).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// Returned by any operation on a closed consumer.
    Closed,
    /// The broker reported no metadata for the topic, which usually means it
    /// does not exist rather than that it is empty. An existing but empty topic
    /// still has partitions and assigns normally.
    TopicNotFound,
    /// An operation that needs the partition set was called before
    /// `assign_all` succeeded.
    NotAssigned,
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            ErrorKind::Closed => "consumer is closed",
            ErrorKind::TopicNotFound => "topic not found",
            ErrorKind::NotAssigned => "no partitions assigned yet",
        })
    }
}

/// An error from the driver. Its `Display` is the Go driver's text;
/// [`is`](Error::is) and [`downcast_ref`](Error::downcast_ref) work as on the
/// library's `Error`.
#[derive(Clone)]
pub struct Error {
    inner: Arc<Inner>,
}

struct Inner {
    /// The kind this error is, or wraps directly.
    kind: Option<ErrorKind>,
    /// The whole text, or the context before `: ` when it wraps an error.
    message: String,
    cause: Cause,
}

/// What an error wraps, and so how far `is`, `kind` and `downcast_ref` can see
/// into it.
#[derive(Debug)]
enum Cause {
    /// Wraps nothing: Go's `errors.New`, or a sentinel itself.
    Nothing,
    /// Wraps another driver error (Go's `%w`). `is`, `kind` and `downcast_ref`
    /// look inside it: its kind, what it wraps, every branch of its join.
    Driver(Error),
    /// Wraps any other error: librdkafka's, a `ContextError`. It is not ours to
    /// look into: `is` and `kind` stop here, and `downcast_ref` follows only
    /// its standard `source()` chain.
    Foreign(BoxError),
    /// Go's `errors.Join`: the branches, in order. `is`, `kind` and
    /// `downcast_ref` look into each.
    Joined(Vec<Error>),
}

impl Error {
    /// A kind's own error, as Go's `ErrX` itself.
    pub(crate) fn new(kind: ErrorKind) -> Self {
        Self::build(Some(kind), kind.to_string(), Cause::Nothing)
    }

    /// An error of `kind` with Go's full text, as Go's `fmt.Errorf` with `%w`
    /// of a sentinel: `fmt.Errorf("%w: %q", ErrTopicNotFound, topic)`.
    pub(crate) fn with_kind(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self::build(Some(kind), message.into(), Cause::Nothing)
    }

    /// An error with a text and nothing to look into, as Go's `errors.New`.
    pub(crate) fn msg(message: impl Into<String>) -> Self {
        Self::build(None, message.into(), Cause::Nothing)
    }

    /// `context: source` around another driver error, as Go's
    /// `fmt.Errorf("context: %w", source)`; `is` and `kind` see into it.
    pub(crate) fn wrap_driver(context: impl Into<String>, source: Error) -> Self {
        Self::build(None, context.into(), Cause::Driver(source))
    }

    /// `context: source` around any other error (librdkafka's, a
    /// `ContextError`); `downcast_ref` finds it.
    pub(crate) fn wrap_foreign(context: impl Into<String>, source: impl Into<BoxError>) -> Self {
        Self::build(None, context.into(), Cause::Foreign(source.into()))
    }

    /// The errors joined, as Go's `errors.Join`: the texts on separate lines.
    /// `None` when there is nothing to join, as Go returns nil.
    pub(crate) fn join(errors: impl IntoIterator<Item = Error>) -> Option<Self> {
        let branches: Vec<Error> = errors.into_iter().collect();
        if branches.is_empty() {
            return None;
        }
        Some(Self::build(None, String::new(), Cause::Joined(branches)))
    }

    fn build(kind: Option<ErrorKind>, message: String, cause: Cause) -> Self {
        Error {
            inner: Arc::new(Inner {
                kind,
                message,
                cause,
            }),
        }
    }

    /// The nearest kind: this error's own, else the first one found in what it
    /// wraps, depth-first.
    #[must_use]
    pub fn kind(&self) -> Option<ErrorKind> {
        self.inner.kind.or_else(|| match &self.inner.cause {
            Cause::Driver(source) => source.kind(),
            Cause::Joined(branches) => branches.iter().find_map(Error::kind),
            Cause::Nothing | Cause::Foreign(_) => None,
        })
    }

    /// Whether `kind` is this error's kind or the kind of any driver error it
    /// wraps, through every branch of a joined error: Go's `errors.Is`.
    #[must_use]
    pub fn is(&self, kind: ErrorKind) -> bool {
        self.inner.kind == Some(kind)
            || match &self.inner.cause {
                Cause::Driver(source) => source.is(kind),
                Cause::Joined(branches) => branches.iter().any(|branch| branch.is(kind)),
                Cause::Nothing | Cause::Foreign(_) => false,
            }
    }

    /// The first error of type `T` in this error or anything it wraps,
    /// depth-first: Go's `errors.As`. Finds a `ContextError`, or an error a
    /// fake consumer reported.
    #[must_use]
    pub fn downcast_ref<T: StdError + 'static>(&self) -> Option<&T> {
        if let Some(found) = (self as &dyn StdError).downcast_ref::<T>() {
            return Some(found);
        }
        match &self.inner.cause {
            Cause::Nothing => None,
            Cause::Driver(source) => source.downcast_ref(),
            Cause::Foreign(source) => {
                // A foreign error is not ours to look into, so follow its
                // standard source() chain.
                let mut current: Option<&(dyn StdError + 'static)> = Some(&**source);
                while let Some(error) = current {
                    if let Some(found) = error.downcast_ref::<T>() {
                        return Some(found);
                    }
                    current = error.source();
                }
                None
            }
            Cause::Joined(branches) => branches.iter().find_map(Error::downcast_ref),
        }
    }

    /// The branches of a joined error, in order; empty for any other error.
    #[must_use]
    pub fn joined(&self) -> &[Error] {
        match &self.inner.cause {
            Cause::Joined(branches) => branches,
            _ => &[],
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = &self.inner.message;
        match &self.inner.cause {
            Cause::Nothing => formatter.write_str(message),
            Cause::Driver(source) => write!(formatter, "{message}: {source}"),
            Cause::Foreign(source) => write!(formatter, "{message}: {source}"),
            Cause::Joined(branches) => {
                for (index, branch) in branches.iter().enumerate() {
                    if index > 0 {
                        formatter.write_str("\n")?;
                    }
                    write!(formatter, "{branch}")?;
                }
                Ok(())
            }
        }
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Error")
            .field("kind", &self.inner.kind)
            .field("message", &self.inner.message)
            .field("cause", &self.inner.cause)
            .finish()
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        match &self.inner.cause {
            Cause::Driver(source) => Some(source),
            Cause::Foreign(source) => Some(&**source),
            Cause::Nothing | Cause::Joined(_) => None,
        }
    }
}

// Builds driver errors as the driver does, so the unit tests can check them;
// reachable as `internal::driver::errors`. Each function forwards to the crate-private constructor of the same name on
// `Error`.

/// A kind's own error, as Go's `ErrX` itself.
#[cfg(feature = "test-seams")]
#[must_use]
pub fn new(kind: ErrorKind) -> Error {
    Error::new(kind)
}

/// An error of `kind` with Go's full text.
#[cfg(feature = "test-seams")]
#[must_use]
pub fn with_kind(kind: ErrorKind, message: &str) -> Error {
    Error::with_kind(kind, message)
}

/// An error with a text and nothing to look into.
#[cfg(feature = "test-seams")]
#[must_use]
pub fn msg(message: &str) -> Error {
    Error::msg(message)
}

/// `context: source` around another driver error.
#[cfg(feature = "test-seams")]
#[must_use]
pub fn wrap_driver(context: &str, source: Error) -> Error {
    Error::wrap_driver(context, source)
}

/// `context: source` around any other error.
#[cfg(feature = "test-seams")]
#[must_use]
pub fn wrap_foreign(context: &str, source: impl Into<BoxError>) -> Error {
    Error::wrap_foreign(context, source)
}

/// The errors joined; `None` when there are none.
#[cfg(feature = "test-seams")]
#[must_use]
pub fn join(errors: impl IntoIterator<Item = Error>) -> Option<Error> {
    Error::join(errors)
}
