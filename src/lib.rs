//! Compacted Kafka topics as typed, live, in-memory maps, for tokio.
//!
//! A service declares one binding per topic, waits once at startup until every
//! topic is read to its end, then does typed lookups while the library applies
//! changes in the background.
//!
//! This is the Rust port of `easykafka-config-go`; the crate is under
//! construction and exports nothing yet.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![deny(clippy::await_holding_lock)]

mod binding;
mod codec;
pub mod context;
mod detect;
mod errors;
mod loader;
mod observer;
mod options;
mod registration;
mod store;

pub use errors::{BoxError, Error, ErrorKind};

// Mirrors Go's `internal/`: reachable from outside only with the unstable
// `test-seams` feature, which this crate's own tests switch on.
#[cfg(feature = "test-seams")]
#[doc(hidden)]
pub mod internal;
#[cfg(not(feature = "test-seams"))]
pub(crate) mod internal;
