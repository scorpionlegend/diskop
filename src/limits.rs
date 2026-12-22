//! Configurable resource limits.
//!
//! Parsing untrusted images requires hard bounds on memory, recursion,
//! metadata size, and backing-image chains. [`Limits`] has conservative
//! defaults and can be tightened by callers.
//!
//! Limits are a denial-of-service control, not a correctness guarantee:
//! parsers must still validate every offset and length.
//!
//! ```
//! use diskop::limits::Limits;
//!
//! let mut limits = Limits::default();
//! limits.max_metadata_bytes = 16 * 1024 * 1024;
//! limits.max_backing_chain_depth = 4;
//! assert_eq!(limits.max_backing_chain_depth, 4);
//! ```

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;
const GIB: u64 = 1024 * MIB;

/// Resource limits for parsing untrusted images.
///
/// All values are `u64` so defaults do not depend on the platform's pointer
/// width. The struct is non-exhaustive: start from [`Limits::default`] and
/// override fields. A value of zero generally means "nothing allowed"; a zero
/// decompression ratio or byte limit rejects all decompression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// Maximum bytes held in memory for one metadata structure or region.
    pub max_metadata_bytes: u64,

    /// Maximum size in bytes of a single allocation made while parsing.
    pub max_allocation_bytes: u64,

    /// Maximum total tracked allocation in bytes for one parse operation.
    pub max_total_allocation_bytes: u64,

    /// Maximum partition entries considered from one table, including MBR
    /// primaries and the EBR chain.
    pub max_partition_entries: u64,

    /// Maximum volumes enumerated from one image.
    pub max_volumes: u64,

    /// Maximum entries visited in one directory.
    pub max_directory_entries: u64,

    /// Maximum directory nesting depth.
    pub max_directory_depth: u64,

    /// Maximum image indexes exposed by one archive container.
    pub max_image_indexes: u64,

    /// Maximum backing-image chain depth (parent links followed).
    pub max_backing_chain_depth: u64,

    /// Maximum decompressed-to-compressed ratio for one stream.
    pub max_decompression_ratio: u64,

    /// Maximum decompressed bytes produced by one decompression stream.
    pub max_decompressed_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_metadata_bytes: 64 * MIB,
            max_allocation_bytes: 64 * MIB,
            max_total_allocation_bytes: 256 * MIB,
            max_partition_entries: 4_096,
            max_volumes: 1_024,
            max_directory_entries: 100_000,
            max_directory_depth: 64,
            max_image_indexes: 1_024,
            max_backing_chain_depth: 8,
            max_decompression_ratio: 128,
            max_decompressed_bytes: 4 * GIB,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GIB, Limits, MIB};

    #[test]
    fn defaults_are_conservative_and_documented() {
        let limits = Limits::default();
        assert_eq!(limits.max_metadata_bytes, 64 * MIB);
        assert_eq!(limits.max_allocation_bytes, 64 * MIB);
        assert_eq!(limits.max_total_allocation_bytes, 256 * MIB);
        assert_eq!(limits.max_partition_entries, 4_096);
        assert_eq!(limits.max_volumes, 1_024);
        assert_eq!(limits.max_directory_entries, 100_000);
        assert_eq!(limits.max_directory_depth, 64);
        assert_eq!(limits.max_image_indexes, 1_024);
        assert_eq!(limits.max_backing_chain_depth, 8);
        assert_eq!(limits.max_decompression_ratio, 128);
        assert_eq!(limits.max_decompressed_bytes, 4 * GIB);
    }

    #[test]
    fn defaults_are_internally_consistent() {
        let limits = Limits::default();
        assert!(limits.max_allocation_bytes <= limits.max_total_allocation_bytes);
        assert!(limits.max_metadata_bytes <= limits.max_total_allocation_bytes);
        assert!(limits.max_backing_chain_depth > 0);
        assert!(limits.max_decompression_ratio > 0);
        assert!(limits.max_decompressed_bytes > 0);
    }

    #[test]
    fn limits_can_be_customized() {
        let limits = Limits {
            max_metadata_bytes: 16 * MIB,
            max_directory_depth: 8,
            ..Limits::default()
        };

        assert_eq!(limits.max_metadata_bytes, 16 * MIB);
        assert_eq!(limits.max_directory_depth, 8);
        assert_ne!(limits, Limits::default());
    }

    #[test]
    fn limits_are_copy_and_send_sync() {
        fn assert_copy<T: Copy>() {}
        fn assert_send_sync<T: Send + Sync>() {}

        assert_copy::<Limits>();
        assert_send_sync::<Limits>();
    }
}
