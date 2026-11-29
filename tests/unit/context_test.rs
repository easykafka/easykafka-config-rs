//! `Context`: cancellation, deadlines, `without_cancel` and propagation from
//! parent to child, one scenario per test. Every test runs on paused tokio time
//! and moves the clock with `advance`, so deadlines pass exactly when the test
//! says.

// Deadlines are compared as seconds in `f64`. The comparisons are exact: the
// clock is paused, so a deadline is exactly what the test set, and values such
// as `1.0` or `1.5` have exact `f64` forms.
#![expect(clippy::float_cmp, reason = "exact deadlines on a paused clock")]

use std::time::Duration;

use easykafka_config::context::{
    Context, ContextError, background, with_cancel, with_deadline, with_timeout, without_cancel,
};
use pretty_assertions::assert_eq;
use tokio::time::{Instant, advance, timeout};

#[tokio::test(start_paused = true)]
async fn background_never_ends() {
    let context = background();

    advance(Duration::from_secs(3600)).await;

    assert_eq!(context.err(), None);
    assert_eq!(context.deadline(), None);
    assert!(context_is_not_done(&context).await);
}

#[tokio::test(start_paused = true)]
async fn cancel_ends_context() {
    let (context, cancel) = with_cancel(&background());

    cancel.cancel();

    assert_eq!(context.err(), Some(ContextError::Canceled));
    assert_eq!(context.deadline(), None);
    assert!(context_is_done(&context).await);
}

#[tokio::test(start_paused = true)]
async fn dropped_cancel_func_does_not_cancel() {
    let (context, cancel) = with_cancel(&background());
    drop(cancel);

    advance(Duration::from_secs(3600)).await;

    assert_eq!(context.err(), None);
    assert_eq!(context.deadline(), None);
    assert!(context_is_not_done(&context).await);
}

#[tokio::test(start_paused = true)]
async fn timeout_not_yet_reached() {
    let start = Instant::now();
    let (context, _cancel) = with_timeout(&background(), Duration::from_secs(1));

    advance(Duration::from_millis(999)).await;

    assert_eq!(context.err(), None);
    assert_eq!(deadline_after_start_in_secs(&context, start), 1.0);
    assert!(context_is_not_done(&context).await);
}

#[tokio::test(start_paused = true)]
async fn timeout_reached() {
    let start = Instant::now();
    let (context, _cancel) = with_timeout(&background(), Duration::from_secs(1));

    advance(Duration::from_secs(1)).await;

    assert_eq!(context.err(), Some(ContextError::DeadlineExceeded));
    assert_eq!(deadline_after_start_in_secs(&context, start), 1.0);
    assert!(context_is_done(&context).await);
}

#[tokio::test(start_paused = true)]
async fn deadline_now_ends_at_once() {
    let start = Instant::now();
    let (context, _cancel) = with_deadline(&background(), start.into_std());

    assert_eq!(context.err(), Some(ContextError::DeadlineExceeded));
    assert_eq!(deadline_after_start_in_secs(&context, start), 0.0);
    assert!(context_is_done(&context).await);
}

#[tokio::test(start_paused = true)]
async fn cancel_before_deadline() {
    let start = Instant::now();
    let (context, cancel) = with_timeout(&background(), Duration::from_secs(1));

    advance(Duration::from_millis(500)).await;
    cancel.cancel();
    advance(Duration::from_millis(1500)).await;

    assert_eq!(context.err(), Some(ContextError::Canceled));
    assert_eq!(deadline_after_start_in_secs(&context, start), 1.0);
    assert!(context_is_done(&context).await);
}

#[tokio::test(start_paused = true)]
async fn cancel_at_deadline_comes_after_it() {
    let start = Instant::now();
    let (context, cancel) = with_timeout(&background(), Duration::from_secs(1));

    advance(Duration::from_secs(1)).await;
    cancel.cancel();
    advance(Duration::from_secs(1)).await;

    assert_eq!(context.err(), Some(ContextError::DeadlineExceeded));
    assert_eq!(deadline_after_start_in_secs(&context, start), 1.0);
    assert!(context_is_done(&context).await);
}

#[tokio::test(start_paused = true)]
async fn cancel_after_deadline_keeps_deadline_exceeded() {
    let start = Instant::now();
    let (context, cancel) = with_timeout(&background(), Duration::from_secs(1));

    advance(Duration::from_secs(2)).await;
    cancel.cancel();
    advance(Duration::from_secs(1)).await;

    assert_eq!(context.err(), Some(ContextError::DeadlineExceeded));
    assert_eq!(deadline_after_start_in_secs(&context, start), 1.0);
    assert!(context_is_done(&context).await);
}

#[tokio::test(start_paused = true)]
async fn child_ends_with_cancelled_parent() {
    let (parent, cancel_parent) = with_cancel(&background());
    let (child, _cancel_child) = with_cancel(&parent);

    advance(Duration::from_millis(500)).await;
    cancel_parent.cancel();
    advance(Duration::from_millis(500)).await;

    assert_eq!(child.err(), Some(ContextError::Canceled));
    assert_eq!(child.deadline(), None);
    assert!(context_is_done(&child).await);
}

#[tokio::test(start_paused = true)]
async fn grandchild_ends_with_cancelled_root() {
    let start = Instant::now();
    let (root, cancel_root) = with_cancel(&background());
    let (child, _cancel_child) = with_timeout(&root, Duration::from_secs(10));
    let (grandchild, _cancel_grandchild) = with_cancel(&child);

    cancel_root.cancel();

    assert_eq!(grandchild.err(), Some(ContextError::Canceled));
    assert_eq!(deadline_after_start_in_secs(&grandchild, start), 10.0);
    assert!(context_is_done(&grandchild).await);
}

#[tokio::test(start_paused = true)]
async fn cancelled_child_leaves_parent_open() {
    let (parent, _cancel_parent) = with_cancel(&background());
    let (_child, cancel_child) = with_cancel(&parent);

    cancel_child.cancel();
    advance(Duration::from_secs(1)).await;

    assert_eq!(parent.err(), None);
    assert_eq!(parent.deadline(), None);
    assert!(context_is_not_done(&parent).await);
}

#[tokio::test(start_paused = true)]
async fn child_inherits_earlier_parent_deadline() {
    let start = Instant::now();
    let (parent, _cancel_parent) = with_timeout(&background(), Duration::from_secs(1));
    let (child, _cancel_child) = with_timeout(&parent, Duration::from_secs(5));

    advance(Duration::from_secs(2)).await;

    assert_eq!(child.err(), Some(ContextError::DeadlineExceeded));
    assert_eq!(deadline_after_start_in_secs(&child, start), 1.0);
    assert!(context_is_done(&child).await);
}

#[tokio::test(start_paused = true)]
async fn child_keeps_own_earlier_deadline() {
    let start = Instant::now();
    let (parent, _cancel_parent) = with_timeout(&background(), Duration::from_secs(5));
    let (child, _cancel_child) = with_timeout(&parent, Duration::from_secs(1));

    advance(Duration::from_secs(2)).await;

    assert_eq!(child.err(), Some(ContextError::DeadlineExceeded));
    assert_eq!(deadline_after_start_in_secs(&child, start), 1.0);
    assert!(context_is_done(&child).await);
}

#[tokio::test(start_paused = true)]
async fn child_deadline_before_parent_cancel() {
    let start = Instant::now();
    let (parent, cancel_parent) = with_cancel(&background());
    let (child, _cancel_child) = with_timeout(&parent, Duration::from_secs(1));

    advance(Duration::from_secs(2)).await;
    cancel_parent.cancel();
    advance(Duration::from_secs(1)).await;

    assert_eq!(child.err(), Some(ContextError::DeadlineExceeded));
    assert_eq!(deadline_after_start_in_secs(&child, start), 1.0);
    assert!(context_is_done(&child).await);
}

#[tokio::test(start_paused = true)]
async fn parent_cancel_before_child_deadline() {
    let start = Instant::now();
    let (parent, cancel_parent) = with_cancel(&background());
    let (child, _cancel_child) = with_timeout(&parent, Duration::from_secs(1));

    advance(Duration::from_millis(500)).await;
    cancel_parent.cancel();
    advance(Duration::from_millis(1500)).await;

    assert_eq!(child.err(), Some(ContextError::Canceled));
    assert_eq!(deadline_after_start_in_secs(&child, start), 1.0);
    assert!(context_is_done(&child).await);
}

#[tokio::test(start_paused = true)]
async fn without_cancel_ignores_cancelled_parent() {
    let (parent, cancel_parent) = with_cancel(&background());
    let context = without_cancel(&parent);

    cancel_parent.cancel();
    advance(Duration::from_secs(1)).await;

    assert_eq!(context.err(), None);
    assert_eq!(context.deadline(), None);
    assert!(context_is_not_done(&context).await);
}

#[tokio::test(start_paused = true)]
async fn without_cancel_drops_parent_deadline() {
    let (parent, _cancel_parent) = with_timeout(&background(), Duration::from_secs(1));
    let context = without_cancel(&parent);

    advance(Duration::from_secs(2)).await;

    assert_eq!(context.err(), None);
    assert_eq!(context.deadline(), None);
    assert!(context_is_not_done(&context).await);
}

#[tokio::test(start_paused = true)]
async fn child_of_without_cancel_is_detached() {
    let (parent, cancel_parent) = with_cancel(&background());
    let (child, _cancel_child) = with_cancel(&without_cancel(&parent));

    cancel_parent.cancel();
    advance(Duration::from_secs(1)).await;

    assert_eq!(child.err(), None);
    assert_eq!(child.deadline(), None);
    assert!(context_is_not_done(&child).await);
}

/// How many seconds after `start` the context's deadline lies (fractions
/// included), so a test can compare it with a plain number. Kept here rather
/// than under `helpers/` because only these tests use it.
///
/// # Panics
///
/// If the context has no deadline.
fn deadline_after_start_in_secs(context: &Context, start: Instant) -> f64 {
    let deadline = context.deadline().expect("the context has no deadline");
    (deadline - start.into_std()).as_secs_f64()
}

/// Whether `done()` has already completed, checked without waiting: a zero
/// timeout polls `done()` once, and succeeds only if the context has ended.
async fn context_is_done(context: &Context) -> bool {
    timeout(Duration::ZERO, context.done()).await.is_ok()
}

/// Whether the context is still open: `done()` has not completed yet.
async fn context_is_not_done(context: &Context) -> bool {
    !context_is_done(context).await
}
