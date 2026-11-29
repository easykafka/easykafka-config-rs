//! Cancellation and deadlines for the lifecycle calls, as Go's `context`
//! package gives them.
//!
//! A [`Context`] ends when its [`CancelFunc`] is called, when its deadline
//! passes, or when its parent ends, whichever comes first; [`Context::err`] then
//! says which. [`background`] never ends, and [`without_cancel`] detaches a
//! context from its parent's end.
//!
//! Deadlines are measured on tokio's clock, so a test that pauses tokio time
//! sees them pass as it advances the clock.

use std::cmp::Ordering;
use std::fmt;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use tokio::time::Instant as TokioInstant;
use tokio_util::sync::CancellationToken;

/// Why a [`Context`] ended: Go's `context.Canceled` and
/// `context.DeadlineExceeded`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ContextError {
    /// The context, or one of its parents, was cancelled.
    Canceled,
    /// The context's deadline, or one of its parents', passed.
    DeadlineExceeded,
}

impl fmt::Display for ContextError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            ContextError::Canceled => "context canceled",
            ContextError::DeadlineExceeded => "context deadline exceeded",
        })
    }
}

impl std::error::Error for ContextError {}

/// Carries cancellation and a deadline to the library's lifecycle calls, as
/// Go's `context.Context` does.
///
/// Cheap to clone: clones share the same state.
#[derive(Clone)]
pub struct Context {
    /// `None` for a context that never ends: [`background`] and
    /// [`without_cancel`].
    scope: Option<Arc<Scope>>,
}

/// Cancels the [`Context`] it was returned with, and every context derived from
/// it. Calling it again does nothing.
///
/// Dropping it does **not** cancel, unlike a guard; a context whose cancel
/// function is dropped ends only by its deadline or its parent.
#[derive(Clone)]
pub struct CancelFunc {
    scope: Arc<Scope>,
}

/// The state of a context that can end.
struct Scope {
    /// Cancelled with this scope, and by the parent scope's token as a child.
    token: CancellationToken,
    /// The earliest deadline of this scope and its parents.
    deadline: Option<TokioInstant>,
    /// When the cancel function was first called.
    canceled_at: OnceLock<TokioInstant>,
    parent: Option<Arc<Scope>>,
}

/// Returns a context that is never cancelled and has no deadline: the root of
/// every other context.
#[must_use]
pub fn background() -> Context {
    Context { scope: None }
}

/// Returns a child of `parent` that also ends when the returned
/// [`CancelFunc`] is called.
#[must_use]
pub fn with_cancel(parent: &Context) -> (Context, CancelFunc) {
    derive(parent, None)
}

/// Returns a child of `parent` that also ends `timeout` from now.
#[must_use]
pub fn with_timeout(parent: &Context, timeout: Duration) -> (Context, CancelFunc) {
    derive(parent, Some(TokioInstant::now() + timeout))
}

/// Returns a child of `parent` that also ends at `deadline`. A parent's
/// earlier deadline still applies.
#[must_use]
pub fn with_deadline(parent: &Context, deadline: Instant) -> (Context, CancelFunc) {
    derive(parent, Some(TokioInstant::from_std(deadline)))
}

/// Returns a context that does not end when `parent` ends: it is never
/// cancelled, has no deadline and reports no error.
#[must_use]
pub fn without_cancel(parent: &Context) -> Context {
    let _ = parent;
    background()
}

/// Builds a child of `parent` that also ends at `deadline`, if one is given,
/// or when the returned [`CancelFunc`] is called. Shared by `with_cancel`,
/// `with_timeout` and `with_deadline`.
fn derive(parent: &Context, deadline: Option<TokioInstant>) -> (Context, CancelFunc) {
    // `None` when the parent can never end (`background`, `without_cancel`).
    let parent_scope = parent.scope.clone();

    // A child of a context that can end gets a child of its token, so
    // cancelling the parent cancels the child too, never the other way round.
    // A context that can never end has no token, so its child starts a fresh
    // one that only its own cancel function triggers.
    let token = match &parent_scope {
        Some(parent_scope) => parent_scope.token.child_token(),
        None => CancellationToken::new(),
    };

    // The child ends at the earlier of its parent's deadline and its own.
    // Storing that one deadline here lets `err`, `deadline` and `done` read it
    // without walking up the parents. It is only an instant: no timer runs.
    let inherited_deadline = parent_scope
        .as_ref()
        .and_then(|parent_scope| parent_scope.deadline);
    let deadline = match (inherited_deadline, deadline) {
        (Some(inherited_deadline), Some(own_deadline)) => {
            Some(inherited_deadline.min(own_deadline))
        }
        (inherited_deadline, own_deadline) => inherited_deadline.or(own_deadline),
    };

    // The context and its cancel function share one scope, so a cancel is
    // seen at once through every clone of the context. The link to the parent
    // lets `err` tell when, and why, a parent ended.
    let scope = Arc::new(Scope {
        token,
        deadline,
        canceled_at: OnceLock::new(),
        parent: parent_scope,
    });
    (
        Context {
            scope: Some(Arc::clone(&scope)),
        },
        CancelFunc { scope },
    )
}

impl Context {
    /// Resolves once the context has ended: cancelled, past its deadline, or
    /// its parent ended. Never resolves for a context that cannot end.
    pub async fn done(&self) {
        #[expect(clippy::manual_let_else, reason = "the match names both cases")]
        let scope = match &self.scope {
            Some(scope) => scope,
            // A context that can never end waits forever, as Go's
            // `Background().Done()` does.
            None => return std::future::pending().await,
        };
        match scope.deadline {
            Some(deadline) => {
                tokio::select! {
                    () = scope.token.cancelled() => {}
                    () = tokio::time::sleep_until(deadline) => {}
                }
            }
            None => scope.token.cancelled().await,
        }
    }

    /// Why the context ended, or `None` while it has not.
    #[must_use]
    pub fn err(&self) -> Option<ContextError> {
        let scope = self.scope.as_ref()?;
        scope.ended(TokioInstant::now()).map(|(_, reason)| reason)
    }

    /// The time at which the context ends by itself, if it has one: the
    /// earliest deadline of the context and its parents.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        self.scope.as_ref()?.deadline.map(TokioInstant::into_std)
    }
}

impl fmt::Debug for Context {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Context")
            .field("deadline", &self.deadline())
            .field("err", &self.err())
            .finish()
    }
}

impl CancelFunc {
    /// Cancels the context and every context derived from it. Calling it
    /// again, or after the context has ended for another reason, changes
    /// nothing.
    pub fn cancel(&self) {
        self.scope.canceled_at.get_or_init(TokioInstant::now);
        self.scope.token.cancel();
    }
}

impl fmt::Debug for CancelFunc {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("CancelFunc").finish_non_exhaustive()
    }
}

impl Scope {
    /// When and why this scope ended, as of `now`. Go records only the first
    /// reason; the earliest of a cancel, a parent's end and the deadline is
    /// that reason. A cancel at the very instant of the deadline comes after
    /// it.
    fn ended(&self, now: TokioInstant) -> Option<(TokioInstant, ContextError)> {
        let mut ended = self
            .canceled_at
            .get()
            .map(|&at| (at, ContextError::Canceled));
        if let Some(parent) = &self.parent {
            ended = earliest(ended, parent.ended(now));
        }
        if let Some(deadline) = self.deadline.filter(|deadline| now >= *deadline) {
            ended = earliest(ended, Some((deadline, ContextError::DeadlineExceeded)));
        }
        ended
    }
}

/// Of two ways a context may have ended, each a time and a reason, the one
/// that happened first. `None` means that way has not happened.
fn earliest(
    first: Option<(TokioInstant, ContextError)>,
    second: Option<(TokioInstant, ContextError)>,
) -> Option<(TokioInstant, ContextError)> {
    let (first, second) = match (first, second) {
        (Some(first), Some(second)) => (first, second),
        // At most one of them happened: that one, or none.
        (first, second) => return first.or(second),
    };
    let (first_at, first_reason) = first;
    let (second_at, _) = second;
    let earlier = match first_at.cmp(&second_at) {
        Ordering::Less => first,
        Ordering::Greater => second,
        // Both at the same instant. In Go the deadline's timer has already
        // fired by then, so a cancel at the very instant of the deadline
        // comes after it: the deadline wins the tie.
        Ordering::Equal => {
            if first_reason == ContextError::DeadlineExceeded {
                first
            } else {
                second
            }
        }
    };
    Some(earlier)
}
