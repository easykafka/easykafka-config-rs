//! The error model, one scenario per test: each builds an error the way the
//! library will, then checks its text, `kind`, `is` through wrapped and joined
//! errors, its source, its joined branches and what `downcast_ref` finds (the
//! driver's error, a `ContextError`, a foreign error).

use std::error::Error as _;
use std::num::ParseIntError;

use easykafka_config::context::ContextError;
use easykafka_config::internal::driver::{
    self, Error as DriverError, ErrorKind as DriverErrorKind,
};
use easykafka_config::internal::errors;
use easykafka_config::{Error, ErrorKind};
use pretty_assertions::assert_eq;

#[test]
fn sentinel() {
    // var ErrInvalidBinding = errors.New("invalid binding")
    let error = errors::new(ErrorKind::InvalidBinding);

    assert_eq!(error.to_string(), "invalid binding");
    assert_eq!(error.kind(), Some(ErrorKind::InvalidBinding));
    assert!(error.is(ErrorKind::InvalidBinding));
    assert!(!error.is(ErrorKind::EmptyTopic));
    assert!(error.source().is_none());
    assert!(error.joined().is_empty());
}

#[test]
fn sentinel_wrapped_with_w() {
    // fmt.Errorf("%w: %q", ErrUnknownBinding, name)
    let error = errors::with_kind(ErrorKind::UnknownBinding, "unknown binding: \"prices\"");

    assert_eq!(error.to_string(), "unknown binding: \"prices\"");
    assert_eq!(error.kind(), Some(ErrorKind::UnknownBinding));
    assert!(error.is(ErrorKind::UnknownBinding));
    assert!(!error.is(ErrorKind::InvalidBinding));
    assert!(error.source().is_none());
}

#[test]
fn error_wrapped_with_w() {
    // fmt.Errorf("easykafkaconfig: %w", err)
    let error = errors::wrap_library("easykafkaconfig", errors::new(ErrorKind::NoBindings));

    assert_eq!(error.to_string(), "easykafkaconfig: no bindings registered");
    assert_eq!(error.kind(), Some(ErrorKind::NoBindings));
    assert!(error.is(ErrorKind::NoBindings));

    // Like Go's %w, the inner error stays reachable as the source, not only as text.
    assert_eq!(
        error.source().map(ToString::to_string),
        Some("no bindings registered".to_owned())
    );
}

#[test]
fn error_formatted_with_v_breaks_the_chain() {
    // fmt.Errorf("easykafkaconfig: %v", err): the same text, nothing to look into
    let error = errors::msg("easykafkaconfig: no bindings registered");

    assert_eq!(error.to_string(), "easykafkaconfig: no bindings registered");
    assert_eq!(error.kind(), None);
    assert!(!error.is(ErrorKind::NoBindings));
    assert!(error.source().is_none());
}

#[test]
fn driver_error_wrapped() {
    // fmt.Errorf("binding %q: %w", name, driverErr)
    let error = errors::wrap_driver(
        "binding \"prices\"",
        driver::errors::with_kind(
            DriverErrorKind::TopicNotFound,
            "topic not found: \"prices\"",
        ),
    );

    assert_eq!(
        error.to_string(),
        "binding \"prices\": topic not found: \"prices\""
    );

    // The library's kinds and the driver's are separate: the driver error is
    // found with downcast_ref and asked with its own is().
    assert_eq!(error.kind(), None);
    let driver_error = error.downcast_ref::<DriverError>().unwrap();
    assert!(driver_error.is(DriverErrorKind::TopicNotFound));
    assert!(!driver_error.is(DriverErrorKind::Closed));

    assert_eq!(
        error.source().map(ToString::to_string),
        Some("topic not found: \"prices\"".to_owned())
    );
}

#[test]
fn context_error_wrapped() {
    // fmt.Errorf("binding %q: %w", name, ctx.Err())
    let error = errors::wrap_foreign("binding \"prices\"", ContextError::DeadlineExceeded);

    assert_eq!(
        error.to_string(),
        "binding \"prices\": context deadline exceeded"
    );
    assert_eq!(error.kind(), None);
    assert_eq!(
        error.downcast_ref::<ContextError>(),
        Some(&ContextError::DeadlineExceeded)
    );
}

#[test]
fn context_error_inside_driver_error() {
    // A context error two levels down, through a driver error.
    let error = errors::wrap_driver(
        "binding \"a\"",
        driver::errors::wrap_foreign("fetching metadata for topic \"a\"", ContextError::Canceled),
    );

    assert_eq!(
        error.to_string(),
        "binding \"a\": fetching metadata for topic \"a\": context canceled"
    );
    assert_eq!(
        error.downcast_ref::<ContextError>(),
        Some(&ContextError::Canceled)
    );
    let driver_error = error.downcast_ref::<DriverError>().unwrap();
    assert_eq!(driver_error.kind(), None);
    assert_eq!(
        driver_error.downcast_ref::<ContextError>(),
        Some(&ContextError::Canceled)
    );
}

#[test]
fn joined() {
    // errors.Join(errs...)
    let error = errors::join([
        errors::with_kind(
            ErrorKind::InvalidBinding,
            "invalid binding: Name is required",
        ),
        errors::with_kind(
            ErrorKind::InvalidBinding,
            "invalid binding \"\": Topic is required",
        ),
    ])
    .unwrap();

    assert_eq!(
        error.to_string(),
        "invalid binding: Name is required\ninvalid binding \"\": Topic is required"
    );
    assert_eq!(error.kind(), Some(ErrorKind::InvalidBinding));
    assert!(error.is(ErrorKind::InvalidBinding));

    // A join has branches, not a source.
    assert!(error.source().is_none());
    assert_eq!(
        error
            .joined()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        [
            "invalid binding: Name is required",
            "invalid binding \"\": Topic is required"
        ]
    );
}

#[test]
fn joined_nothing_is_none() {
    // errors.Join() of no errors is nil.
    assert!(errors::join(Vec::<Error>::new()).is_none());
}

#[test]
fn kind_found_in_a_later_joined_branch() {
    // fmt.Errorf("easykafkaconfig: warm-up failed: %w", errors.Join(...)): the
    // first branch wraps only a driver error, so kind() finds the second's.
    let error = errors::wrap_library(
        "easykafkaconfig: warm-up failed",
        errors::join([
            errors::wrap_driver(
                "binding \"a\"",
                driver::errors::new(DriverErrorKind::Closed),
            ),
            errors::with_kind(
                ErrorKind::EmptyTopic,
                "binding \"b\" on topic \"b\": topic is empty",
            ),
        ])
        .unwrap(),
    );

    assert_eq!(
        error.to_string(),
        "easykafkaconfig: warm-up failed: binding \"a\": consumer is closed\n\
         binding \"b\" on topic \"b\": topic is empty"
    );
    assert_eq!(error.kind(), Some(ErrorKind::EmptyTopic));
    assert!(error.is(ErrorKind::EmptyTopic));
    assert!(!error.is(ErrorKind::WarmupTimeout));
    assert!(error.joined().is_empty());
    let driver_error = error.downcast_ref::<DriverError>().unwrap();
    assert_eq!(driver_error.to_string(), "consumer is closed");
    assert!(driver_error.is(DriverErrorKind::Closed));
}

#[test]
fn foreign_error_wrapped() {
    // fmt.Errorf("record key %q is not an int64: %w", raw, err)
    let error = errors::wrap_foreign(
        "record key \"x\" is not an int64",
        "x".parse::<i64>().unwrap_err(),
    );

    assert_eq!(
        error.to_string(),
        "record key \"x\" is not an int64: invalid digit found in string"
    );
    assert_eq!(error.kind(), None);
    assert_eq!(
        error.source().map(ToString::to_string),
        Some("invalid digit found in string".to_owned())
    );
    assert!(error.downcast_ref::<ParseIntError>().is_some());
    assert!(error.downcast_ref::<DriverError>().is_none());
}
