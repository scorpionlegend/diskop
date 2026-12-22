//! Byte sources and random-access I/O.
//!
//! Diskop reads images through the [`ReadAt`] abstraction rather than through
//! `Seek` + `Read`, so that a single source can serve multiple concurrent
//! views and so that every read can be bounds-checked explicitly.
//!
//! Submodules:
//!
//! - [`read_at`]: the core random-access trait (implemented);
//! - `file`: file-backed sources (planned);
//! - `memory`: memory-backed sources for tests and small metadata (planned);
//! - `adapters`: sub-range, buffered, and limited views (planned).

pub mod read_at;

pub use read_at::ReadAt;
