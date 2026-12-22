//! Byte sources and random-access I/O.
//!
//! Diskop reads images through the [`ReadAt`] abstraction rather than through
//! `Seek` + `Read`, so that a single source can serve multiple concurrent
//! views and so that every read can be bounds-checked explicitly.
//!
//! Submodules:
//!
//! - [`read_at`]: the core random-access trait (implemented);
//! - `file`: file-backed sources using positional reads on Windows and Unix
//!   (implemented where the platform provides positional I/O);
//! - `memory`: memory-backed sources for tests and small metadata
//!   (implemented);
//! - `adapters`: sub-range, buffered, and limited views (implemented:
//!   [`SubRange`]; buffered views planned).

pub mod adapters;
pub mod read_at;

#[cfg(any(unix, windows))]
pub mod file;

pub mod memory;

pub use adapters::SubRange;
pub use read_at::ReadAt;

#[cfg(any(unix, windows))]
pub use file::FileSource;
