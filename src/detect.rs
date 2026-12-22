//! Disk-image format identification.
//!
//! Detection is based on documented magic numbers and structural probes.
//! Ambiguous or contradictory signatures must produce an error rather than a
//! guess, and every probe is subject to the limits in [`crate::limits`].
