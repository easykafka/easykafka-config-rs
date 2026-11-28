//! Integration tests: the driver and the loader against a real broker (Docker).
//!
//! One binary for the whole suite; directories are modules and mirror the Go
//! repository's `tests/integration/`.

// Lints that are noise in test code, as the Go linter config exempts tests/:
// long table-driven tests, literal fixtures, numeric casts in assertions, and
// helpers with fixed signatures.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::items_after_statements,
    clippy::missing_panics_doc,
    clippy::needless_pass_by_value,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::unreadable_literal
)]
