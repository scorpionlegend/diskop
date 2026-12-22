//! Volume discovery and enumeration.
//!
//! A volume is a contiguous region of a disk image described by a partition
//! table or container metadata. This module exposes sector size, extent
//! information, and volume identifiers to filesystem layers without
//! depending on any particular filesystem implementation.
