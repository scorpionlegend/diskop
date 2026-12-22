//! Shared error types.
//!
//! All fallible public APIs return [`Result`] with an error that carries
//! context about the operation, the offending offset or length when known,
//! and the underlying cause.
