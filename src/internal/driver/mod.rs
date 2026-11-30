//! The Kafka driver: the only module that may use `rdkafka`.

mod config;
mod consumer;
// Public so the unit tests can build driver errors; outside the crate it is
// reachable only with `test-seams`, like everything under `internal`.
pub mod errors;
mod event;
mod throttle;

#[cfg_attr(
    not(feature = "test-seams"),
    expect(unused_imports, reason = "used by the driver from the next phase on")
)]
pub use errors::{Error, ErrorKind};
