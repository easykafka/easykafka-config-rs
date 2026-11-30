//! `Error` and `ErrorKind` of the public API.
//!
//! The library never terminates the process: an empty required topic, a
//! malformed record or a lost broker surfaces as an error, as loader lifecycle
//! state, or through the `Observer`. Only the service decides whether it should
//! stop.

// The constructors come into use as the library is ported; until then only the
// tests reach them, through `test-seams`.
#![cfg_attr(
    not(feature = "test-seams"),
    expect(dead_code, reason = "used by the library from the next phases on")
)]

use std::error::Error as StdError;
use std::fmt;
use std::sync::Arc;

use crate::internal::driver;

/// A boxed error, as user-supplied functions return it.
pub type BoxError = Box<dyn StdError + Send + Sync + 'static>;

/// What went wrong, one kind per Go sentinel error. Ask an [`Error`] with
/// [`is`](Error::is), which looks through wrapped and joined errors, or with
/// [`kind`](Error::kind).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// A `Binding` is not usable: a missing `name`, `topic`, `decode_key` or
    /// `decode_value`, or `verify_key_agreement` without `key_from_value`.
    /// Returned by `Binding::validate`; a programmer error, so `bind` panics on
    /// it rather than returning it.
    InvalidBinding,
    /// A topic held no records when it was read to its end, and the binding did
    /// not set `allow_empty`. `start` reports it; whether an empty topic should
    /// stop the service is the service's decision.
    EmptyTopic,
    /// `with_warmup_timeout` elapsed before every topic had been read. The
    /// usual cause is a partition whose leader never answers, so no
    /// end-of-partition ever arrives.
    WarmupTimeout,
    /// `bind` was called on a loader that is already running. The topic set is
    /// fixed before `start`; a programmer error, so `bind` panics.
    BindAfterStart,
    /// `start` was called twice on one loader.
    AlreadyStarted,
    /// `start` was called before anything was bound, which would otherwise
    /// succeed while loading nothing.
    NoBindings,
    /// `lookup_raw` was given a name no binding uses.
    UnknownBinding,
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            ErrorKind::InvalidBinding => "invalid binding",
            ErrorKind::EmptyTopic => "topic is empty",
            ErrorKind::WarmupTimeout => "warm-up timed out",
            ErrorKind::BindAfterStart => "bind after start",
            ErrorKind::AlreadyStarted => "loader already started",
            ErrorKind::NoBindings => "no bindings registered",
            ErrorKind::UnknownBinding => "unknown binding",
        })
    }
}

/// An error from the library. Its `Display` is the Go library's text, byte for
/// byte.
///
/// - [`is`](Error::is) asks whether a kind is anywhere in it, through wrapped
///   errors and every branch of a joined one, as Go's `errors.Is` does.
/// - [`downcast_ref`](Error::downcast_ref) finds an error of a given type in
///   it, as Go's `errors.As` does: the driver's error, a `ContextError`, or an
///   error a user's function returned.
///
/// Cheap to clone: clones share the same error.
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
    /// Wraps a library error (Go's `%w`). `is`, `kind` and `downcast_ref` look
    /// inside it: its kind, what it wraps, every branch of its join.
    Library(Error),
    /// Wraps a driver error. Only `downcast_ref` looks inside it; the driver's
    /// kinds are not library kinds, so `is` and `kind` stop here.
    Driver(driver::Error),
    /// Wraps any other error: a `ContextError`, a user's decoder error. It is
    /// not ours to look into: `is` and `kind` stop here, and `downcast_ref`
    /// follows only its standard `source()` chain.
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
    /// of a sentinel: `fmt.Errorf("%w: %q", ErrUnknownBinding, name)`.
    pub(crate) fn with_kind(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self::build(Some(kind), message.into(), Cause::Nothing)
    }

    /// An error with a text and nothing to look into, as Go's `errors.New`, or
    /// `fmt.Errorf` with `%v` (which breaks the chain).
    pub(crate) fn msg(message: impl Into<String>) -> Self {
        Self::build(None, message.into(), Cause::Nothing)
    }

    /// `context: source` around a library error, as Go's
    /// `fmt.Errorf("context: %w", source)`; `is` and `kind` see into it.
    pub(crate) fn wrap_library(context: impl Into<String>, source: Error) -> Self {
        Self::build(None, context.into(), Cause::Library(source))
    }

    /// `context: source` around a driver error; `downcast_ref` finds it.
    pub(crate) fn wrap_driver(context: impl Into<String>, source: driver::Error) -> Self {
        Self::build(None, context.into(), Cause::Driver(source))
    }

    /// `context: source` around any other error (a `ContextError`, a user's
    /// error); `downcast_ref` finds it.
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
    /// wraps, depth-first. `None` when it has none, as for a Go error built
    /// with `errors.New` alone.
    #[must_use]
    pub fn kind(&self) -> Option<ErrorKind> {
        self.inner.kind.or_else(|| match &self.inner.cause {
            Cause::Library(source) => source.kind(),
            Cause::Joined(branches) => branches.iter().find_map(Error::kind),
            Cause::Nothing | Cause::Driver(_) | Cause::Foreign(_) => None,
        })
    }

    /// Whether `kind` is this error's kind or the kind of any library error it
    /// wraps, through every branch of a joined error: Go's `errors.Is`.
    #[must_use]
    pub fn is(&self, kind: ErrorKind) -> bool {
        self.inner.kind == Some(kind)
            || match &self.inner.cause {
                Cause::Library(source) => source.is(kind),
                Cause::Joined(branches) => branches.iter().any(|branch| branch.is(kind)),
                Cause::Nothing | Cause::Driver(_) | Cause::Foreign(_) => false,
            }
    }

    /// The first error of type `T` in this error or anything it wraps,
    /// depth-first: Go's `errors.As`. Finds the driver's error, a
    /// `ContextError`, or an error a user's function returned.
    #[must_use]
    pub fn downcast_ref<T: StdError + 'static>(&self) -> Option<&T> {
        if let Some(found) = (self as &dyn StdError).downcast_ref::<T>() {
            return Some(found);
        }
        match &self.inner.cause {
            Cause::Nothing => None,
            Cause::Library(source) => source.downcast_ref(),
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

    /// The branches of a joined error (Go's `errors.Join`), in order; empty for
    /// any other error.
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
            Cause::Library(source) => write!(formatter, "{message}: {source}"),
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
            Cause::Library(source) => Some(source),
            Cause::Driver(source) => Some(source),
            Cause::Foreign(source) => Some(&**source),
            Cause::Nothing | Cause::Joined(_) => None,
        }
    }
}

// Builds library errors as the library does, so the unit tests can check them;
// re-exported as `internal::errors`. Each function forwards to the
// crate-private constructor of the same name on `Error`.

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

/// `context: source` around a library error.
#[cfg(feature = "test-seams")]
#[must_use]
pub fn wrap_library(context: &str, source: Error) -> Error {
    Error::wrap_library(context, source)
}

/// `context: source` around a driver error.
#[cfg(feature = "test-seams")]
#[must_use]
pub fn wrap_driver(context: &str, source: driver::Error) -> Error {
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
