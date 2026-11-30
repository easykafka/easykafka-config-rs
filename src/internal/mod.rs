//! Internals, public only with the unstable `test-seams` feature.

pub mod driver;

/// Builds library errors as the library does, so the unit tests can check the
/// error model. The functions live next to the type, in `src/errors.rs`.
#[cfg(feature = "test-seams")]
pub mod errors {
    pub use crate::errors::{join, msg, new, with_kind, wrap_driver, wrap_foreign, wrap_library};
}
