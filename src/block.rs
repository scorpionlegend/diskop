//! Virtual block access over disk images and partitions.
//!
//! A block device exposes a flat sequence of fixed-size sectors or logical
//! blocks regardless of how the underlying image stores them. This module is
//! responsible for translating logical block addresses into byte ranges and
//! for enforcing bounds checks before any read reaches the byte source.
//!
//! Planned implementations include image-backed block devices,
//! partition-backed block devices, and cached or streaming adapters.
