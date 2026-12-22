//! Byte sources and random-access I/O.
//!
//! Diskop reads images through the `ReadAt` abstraction rather than through
//! `Seek` + `Read`, so that a single source can serve multiple concurrent
//! views and so that every read can be bounds-checked explicitly.
//!
//! Planned submodules:
//!
//! - `read_at`: the core random-access trait;
//! - `file`: file-backed sources;
//! - `memory`: memory-backed sources for tests and small metadata;
//! - `adapters`: sub-range, buffered, and limited views.
