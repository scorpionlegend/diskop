//! Partition-table parsing.
//!
//! The shared model ([`Partition`], [`PartitionScheme`], [`PartitionType`],
//! and [`Guid`]) lives here. The MBR primary-entry parser lives in [`mbr`],
//! the extended-partition chain parser in [`ebr`], and the GPT header parser
//! in [`gpt`].
//!
//! Parsers operate on a byte source and return the shared model; malformed
//! tables produce errors rather than panics.

use std::fmt;
use std::ops::Range;

pub mod ebr;
pub mod gpt;
pub mod mbr;

pub use gpt::GptHeader;
pub use mbr::Mbr;

/// The partitioning scheme a partition came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PartitionScheme {
    /// Master Boot Record, including logical partitions in EBR chains.
    Mbr,
    /// GUID Partition Table.
    Gpt,
}

/// A scheme-specific partition type identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PartitionType {
    /// MBR type code (for example `0x07` or `0xEF`).
    Mbr(u8),
    /// GPT type GUID.
    Gpt(Guid),
}

/// One partition-table entry.
///
/// `start_lba` and `sector_count` are in logical sectors of the device the
/// table was parsed from. Use [`Partition::byte_range`] to convert them with
/// an explicit sector size.
///
/// The struct is non-exhaustive: read fields directly; construction is
/// reserved for the library.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Partition {
    /// Scheme this entry came from.
    pub scheme: PartitionScheme,
    /// One-based partition number as reported by the scheme.
    ///
    /// MBR primaries are 1-4 and logical partitions conventionally start at
    /// 5. GPT entries are numbered from 1.
    pub index: u32,
    /// First logical sector of the partition.
    pub start_lba: u64,
    /// Number of logical sectors in the partition.
    pub sector_count: u64,
    /// Scheme-specific type identifier.
    pub type_id: PartitionType,
    /// Partition name when the scheme stores one (GPT); `None` otherwise.
    pub name: Option<String>,
    /// Scheme-specific unique identifier.
    ///
    /// GPT stores the unique partition GUID here. MBR entries have no
    /// equivalent and use `None`.
    pub unique_id: Option<Guid>,
    /// Raw scheme-specific attribute bits.
    ///
    /// GPT stores its 64-bit attribute field here. MBR entries have no
    /// attributes and use `0`.
    pub attributes: u64,
    /// Raw scheme-specific flags.
    ///
    /// MBR stores its status byte here (`0x80` means active/bootable). GPT
    /// entries have no equivalent byte and use `0`.
    pub flags: u8,
}

impl Partition {
    /// Converts the partition's sector range to a byte range.
    ///
    /// Returns `None` if `sector_size` is zero or the arithmetic overflows
    /// `u64`.
    #[must_use]
    pub fn byte_range(&self, sector_size: u32) -> Option<Range<u64>> {
        if sector_size == 0 {
            return None;
        }
        let sector_size = u64::from(sector_size);
        let start = self.start_lba.checked_mul(sector_size)?;
        let len = self.sector_count.checked_mul(sector_size)?;
        let end = start.checked_add(len)?;
        Some(start..end)
    }
}

/// A 128-bit GUID in canonical (RFC 4122) byte order.
///
/// GPT stores GUIDs with the first three fields little-endian. Use
/// [`Guid::from_efi_bytes`] and [`Guid::to_efi_bytes`] at the on-disk
/// boundary. `Display` uses the standard lowercase `8-4-4-4-12` form.
///
/// # Examples
///
/// ```
/// use diskop::partition::Guid;
///
/// let guid = Guid::from_efi_bytes([
///     0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11,
///     0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B,
/// ]);
/// assert_eq!(guid.to_string(), "c12a7328-f81f-11d2-ba4b-00a0c93ec93b");
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Guid([u8; 16]);

impl Guid {
    /// The all-zero GUID.
    pub const NIL: Self = Self([0; 16]);

    /// Creates a GUID from canonical bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Returns the canonical bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// Converts on-disk (EFI mixed-endian) bytes to a canonical GUID.
    #[must_use]
    pub fn from_efi_bytes(bytes: [u8; 16]) -> Self {
        let mut canonical = bytes;
        canonical[0..4].reverse();
        canonical[4..6].reverse();
        canonical[6..8].reverse();
        Self(canonical)
    }

    /// Converts this GUID to on-disk (EFI mixed-endian) bytes.
    #[must_use]
    pub fn to_efi_bytes(&self) -> [u8; 16] {
        Self::from_efi_bytes(self.0).0
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, byte) in self.0.iter().enumerate() {
            if matches!(index, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::{Guid, Partition, PartitionScheme, PartitionType};

    fn sample_partition() -> Partition {
        Partition {
            scheme: PartitionScheme::Mbr,
            index: 1,
            start_lba: 2048,
            sector_count: 4096,
            type_id: PartitionType::Mbr(0xEF),
            name: None,
            unique_id: None,
            attributes: 0,
            flags: 0x80,
        }
    }

    #[test]
    fn guid_displays_canonically() {
        let guid = Guid::from_bytes([
            0xC1, 0x2A, 0x73, 0x28, 0xF8, 0x1F, 0x11, 0xD2, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E,
            0xC9, 0x3B,
        ]);
        assert_eq!(guid.to_string(), "c12a7328-f81f-11d2-ba4b-00a0c93ec93b");
        assert_eq!(format!("{guid:?}"), "c12a7328-f81f-11d2-ba4b-00a0c93ec93b");
    }

    #[test]
    fn guid_converts_efi_byte_order() {
        let efi = [
            0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E,
            0xC9, 0x3B,
        ];
        let guid = Guid::from_efi_bytes(efi);
        assert_eq!(guid.to_string(), "c12a7328-f81f-11d2-ba4b-00a0c93ec93b");
        assert_eq!(guid.to_efi_bytes(), efi);
    }

    #[test]
    fn nil_guid_is_zero() {
        assert_eq!(
            Guid::NIL.to_string(),
            "00000000-0000-0000-0000-000000000000"
        );
        assert_eq!(Guid::NIL.as_bytes(), &[0; 16]);
    }

    #[test]
    fn partition_byte_range_uses_sector_size() {
        let partition = sample_partition();
        assert_eq!(partition.byte_range(512), Some(1_048_576..3_145_728));
        assert_eq!(partition.byte_range(4096), Some(8_388_608..25_165_824));
        assert_eq!(partition.byte_range(0), None);
    }

    #[test]
    fn partition_byte_range_rejects_overflow() {
        let partition = Partition {
            start_lba: u64::MAX,
            sector_count: 2,
            ..sample_partition()
        };
        assert_eq!(partition.byte_range(512), None);
    }

    #[test]
    fn partition_models_gpt_fields() {
        let partition = Partition {
            scheme: PartitionScheme::Gpt,
            index: 1,
            start_lba: 2048,
            sector_count: 2048,
            type_id: PartitionType::Gpt(Guid::from_bytes([0xAB; 16])),
            name: Some("EFI System".to_owned()),
            unique_id: Some(Guid::from_bytes([0xCD; 16])),
            attributes: 1 << 60,
            flags: 0,
        };
        assert!(matches!(partition.type_id, PartitionType::Gpt(_)));
        assert_eq!(partition.name.as_deref(), Some("EFI System"));
    }

    #[test]
    fn partition_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Partition>();
    }
}
