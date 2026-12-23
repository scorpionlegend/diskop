//! Master Boot Record parsing.
//!
//! The MBR occupies the first 512 bytes of a disk:
//!
//! - bytes 446-509: four 16-byte primary partition entries;
//! - bytes 510-511: the `0x55 0xAA` boot signature.
//!
//! Each entry has a status byte, legacy CHS fields, a type code, and 32-bit
//! LBA start and sector-count fields. CHS is not used for addressing; the LBA
//! fields are authoritative.
//!
//! A type code of `0xEE` marks a protective MBR, which is how GPT disks keep
//! legacy tools from treating the GPT data as free space. Extended partition
//! type codes point at an EBR chain parsed by [`super::ebr`].

use crate::error::{Error, Result};
use crate::io::ReadAt;

use super::{Partition, PartitionScheme, PartitionType};

pub(super) const MBR_SECTOR_SIZE: usize = 512;
pub(super) const ENTRY_TABLE_OFFSET: usize = 446;
pub(super) const ENTRY_SIZE: usize = 16;
pub(super) const ENTRY_COUNT: usize = 4;
pub(super) const PROTECTIVE_TYPE: u8 = 0xEE;

const BOOT_SIGNATURE_OFFSET: usize = 510;
const BOOT_SIGNATURE: [u8; 2] = [0x55, 0xAA];

/// Returns `true` for MBR type codes that denote an extended partition.
pub(super) const fn is_extended_type(type_code: u8) -> bool {
    matches!(type_code, 0x05 | 0x0F | 0x85)
}

/// One raw 16-byte MBR/EBR partition entry.
#[derive(Debug, Clone, Copy)]
pub(super) struct RawEntry {
    pub status: u8,
    pub type_code: u8,
    pub start_lba: u32,
    pub sector_count: u32,
}

impl RawEntry {
    /// Reads entry `slot` (0-3) from a 512-byte sector.
    pub(super) fn read(sector: &[u8; MBR_SECTOR_SIZE], slot: usize) -> Self {
        let offset = ENTRY_TABLE_OFFSET + slot * ENTRY_SIZE;
        let entry = &sector[offset..offset + ENTRY_SIZE];
        Self {
            status: entry[0],
            type_code: entry[4],
            start_lba: u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]),
            sector_count: u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]),
        }
    }

    /// Converts the entry to the shared model. `start_lba` stays as recorded.
    pub(super) fn into_partition(self, index: u32) -> Partition {
        Partition {
            scheme: PartitionScheme::Mbr,
            index,
            start_lba: u64::from(self.start_lba),
            sector_count: u64::from(self.sector_count),
            type_id: PartitionType::Mbr(self.type_code),
            name: None,
            unique_id: None,
            attributes: 0,
            flags: self.status,
        }
    }
}

/// Reads one 512-byte MBR/EBR sector at `offset`.
pub(super) fn read_sector<S: ReadAt + ?Sized>(
    source: &S,
    offset: u64,
    context: &'static str,
) -> Result<[u8; MBR_SECTOR_SIZE]> {
    let mut sector = [0_u8; MBR_SECTOR_SIZE];
    match source.read_exact_at(offset, &mut sector) {
        Ok(()) => Ok(sector),
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
            Err(Error::malformed_at(
                context,
                offset,
                "image is shorter than one 512-byte MBR sector",
            ))
        }
        Err(error) => Err(Error::io_at(context, offset, error)),
    }
}

/// Validates the `0x55AA` boot signature, reporting the absolute offset.
pub(super) fn check_boot_signature(
    sector: &[u8; MBR_SECTOR_SIZE],
    base_offset: u64,
    context: &'static str,
) -> Result<()> {
    let signature = [
        sector[BOOT_SIGNATURE_OFFSET],
        sector[BOOT_SIGNATURE_OFFSET + 1],
    ];
    if signature == BOOT_SIGNATURE {
        return Ok(());
    }
    Err(Error::malformed_at(
        context,
        base_offset.saturating_add(BOOT_SIGNATURE_OFFSET as u64),
        "missing 0x55AA boot signature",
    ))
}

/// A parsed Master Boot Record.
///
/// Only primary entries are represented; the extended-partition EBR chain is
/// parsed separately by [`super::ebr::parse_chain`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mbr {
    partitions: Vec<Partition>,
}

impl Mbr {
    /// Parses the MBR at offset zero of `source`.
    ///
    /// Entries with a type code of zero are treated as empty and omitted.
    /// Entries with a non-zero type are returned even if their LBA fields are
    /// zero. The protective MBR entry, if present, is included in the
    /// partition list.
    ///
    /// # Errors
    ///
    /// Returns a malformed-image error if the source is shorter than 512
    /// bytes or the boot signature is missing, and an I/O error if the source
    /// fails.
    pub fn parse<S: ReadAt + ?Sized>(source: &S) -> Result<Self> {
        let sector = read_sector(source, 0, "parsing MBR")?;
        check_boot_signature(&sector, 0, "parsing MBR")?;

        let mut partitions = Vec::with_capacity(ENTRY_COUNT);
        for slot in 0..ENTRY_COUNT {
            let entry = RawEntry::read(&sector, slot);
            if entry.type_code == 0 {
                continue;
            }
            let index = u32::try_from(slot + 1)
                .map_err(|_| Error::invalid_argument("MBR entry index does not fit in u32"))?;
            partitions.push(entry.into_partition(index));
        }

        Ok(Self { partitions })
    }

    /// Returns the primary partitions in entry order.
    #[must_use]
    pub fn partitions(&self) -> &[Partition] {
        &self.partitions
    }

    /// Returns the protective MBR entry, if one is present.
    #[must_use]
    pub fn protective(&self) -> Option<&Partition> {
        self.partitions
            .iter()
            .find(|partition| matches!(partition.type_id, PartitionType::Mbr(PROTECTIVE_TYPE)))
    }

    /// Returns `true` if this is a protective MBR.
    #[must_use]
    pub fn is_protective(&self) -> bool {
        self.protective().is_some()
    }

    /// Consumes the record and returns its partitions.
    #[must_use]
    pub fn into_partitions(self) -> Vec<Partition> {
        self.partitions
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::Mbr;
    use crate::error::Error;
    use crate::io::ReadAt;
    use crate::partition::{PartitionScheme, PartitionType};

    fn sector() -> [u8; 512] {
        let mut sector = [0_u8; 512];
        sector[510] = 0x55;
        sector[511] = 0xAA;
        sector
    }

    fn write_entry(
        sector: &mut [u8; 512],
        slot: usize,
        status: u8,
        type_code: u8,
        start: u32,
        count: u32,
    ) {
        let offset = 446 + slot * 16;
        sector[offset] = status;
        sector[offset + 4] = type_code;
        sector[offset + 8..offset + 12].copy_from_slice(&start.to_le_bytes());
        sector[offset + 12..offset + 16].copy_from_slice(&count.to_le_bytes());
    }

    fn parse(sector: &[u8; 512]) -> Mbr {
        let source: &[u8] = sector;
        Mbr::parse(&source).unwrap()
    }

    #[test]
    fn parses_primary_entries() {
        let mut sector = sector();
        write_entry(&mut sector, 0, 0x80, 0x07, 2048, 4096);
        write_entry(&mut sector, 1, 0x00, 0xEF, 8192, 2048);

        let mbr = parse(&sector);
        assert_eq!(mbr.partitions().len(), 2);

        let first = &mbr.partitions()[0];
        assert_eq!(first.scheme, PartitionScheme::Mbr);
        assert_eq!(first.index, 1);
        assert_eq!(first.start_lba, 2048);
        assert_eq!(first.sector_count, 4096);
        assert_eq!(first.type_id, PartitionType::Mbr(0x07));
        assert_eq!(first.flags, 0x80);
        assert_eq!(first.attributes, 0);
        assert_eq!(first.name, None);
        assert_eq!(first.byte_range(512), Some(1_048_576..3_145_728));

        let second = &mbr.partitions()[1];
        assert_eq!(second.index, 2);
        assert_eq!(second.type_id, PartitionType::Mbr(0xEF));
    }

    #[test]
    fn ignores_empty_entries_and_keeps_slot_indexes() {
        let mut sector = sector();
        write_entry(&mut sector, 0, 0, 0, 123, 456);
        write_entry(&mut sector, 2, 0, 0x83, 2048, 4096);

        let mbr = parse(&sector);
        assert_eq!(mbr.partitions().len(), 1);
        assert_eq!(mbr.partitions()[0].index, 3);
    }

    #[test]
    fn keeps_nonzero_type_with_zero_length() {
        let mut sector = sector();
        write_entry(&mut sector, 0, 0, 0x83, 0, 0);

        let mbr = parse(&sector);
        assert_eq!(mbr.partitions().len(), 1);
        assert_eq!(mbr.partitions()[0].sector_count, 0);
    }

    #[test]
    fn detects_protective_mbr() {
        let mut sector = sector();
        write_entry(&mut sector, 0, 0, 0xEE, 1, u32::MAX);

        let mbr = parse(&sector);
        assert!(mbr.is_protective());

        let protective = mbr.protective().unwrap();
        assert_eq!(protective.start_lba, 1);
        assert_eq!(protective.sector_count, u64::from(u32::MAX));
    }

    #[test]
    fn rejects_missing_boot_signature() {
        let mut sector = sector();
        sector[510] = 0;
        sector[511] = 0;

        let source: &[u8] = &sector;
        let error = Mbr::parse(&source).unwrap_err();
        match error {
            Error::MalformedImage { offset, .. } => assert_eq!(offset, Some(510)),
            other => panic!("expected malformed image, got {other:?}"),
        }
    }

    #[test]
    fn rejects_truncated_source() {
        let data = vec![0_u8; 100];
        let error = Mbr::parse(&data).unwrap_err();
        match error {
            Error::MalformedImage { .. } => {}
            other => panic!("expected malformed image, got {other:?}"),
        }
    }

    struct Failing;

    impl ReadAt for Failing {
        fn len(&self) -> Option<u64> {
            Some(512)
        }

        fn read_at(&self, _offset: u64, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"))
        }
    }

    #[test]
    fn propagates_io_errors() {
        let error = Mbr::parse(&Failing).unwrap_err();
        match error {
            Error::Io { offset, .. } => assert_eq!(offset, Some(0)),
            other => panic!("expected I/O error, got {other:?}"),
        }
    }

    #[test]
    #[allow(clippy::assert_is_empty)] // emptiness is the assertion
    fn reads_only_the_first_sector() {
        let mut data = sector().to_vec();
        data.extend_from_slice(&[0xFF; 512]);

        let mbr = Mbr::parse(&data).unwrap();
        assert!(mbr.partitions().is_empty());
    }
}
