//! # Diskop
//!
//! Diskop is a Pure Rust library for identifying, inspecting, reading, and
//! eventually writing disk-image formats.
//!
//! The crate is organized around random-access byte sources ([`io`]), format
//! detection ([`detect`]), a common image model ([`image`]), virtual block
//! access ([`block`]), partition tables ([`partition`]), volume enumeration
//! ([`volume`]), and format-specific implementations ([`containers`]).
//!
//! ## Status
//!
//! Diskop is in early development. The API is not stable. The RAW/IMG
//! container is implemented; other formats are planned.
//!
//! ## Safety
//!
//! Diskop treats every image as untrusted input. The crate forbids `unsafe`
//! code and aims to return contextual errors rather than panicking on
//! malformed images.

pub mod block;
pub mod containers;
pub mod detect;
pub mod error;
pub mod image;
pub mod io;
pub mod limits;
pub mod partition;
pub mod volume;

pub use error::{Error, Result};
