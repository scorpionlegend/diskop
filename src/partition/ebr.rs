//! Extended Boot Record (EBR) chain parsing.
//!
//! An extended MBR partition (type `0x05`, `0x0F`, or `0x85`) contains a
//! linked list of EBRs. Each EBR is a 512-byte sector with:
//!
//! - entry 0: a logical partition, relative to the EBR's own LBA;
//! - entry 1: the link to the next EBR, relative to the extended partition's
//!   base LBA;
//! - the `0x55AA` boot signature at offset 510.
//!
//! The chain is bounded by the extended partition's LBA range, the device
//! length, [`Limits::max_partition_entries`], and loop detection on visited
//! EBR LBAs.

use crate::block::BlockDevice;
use crate::error::{Error, Result};
use crate::limits::Limits;

use super::mbr::{self, RawEntry};
use super::{Partition, PartitionScheme, PartitionType};

/// Parses the EBR chain of an extended MBR partition.
///
/// Returns logical partitions with absolute start LBAs, numbered from 5 in
/// discovery order. The extended partition itself is not included; it is
/// already a primary entry.
///
/// The chain is followed while each EBR's second entry has a non-zero type,
/// start LBA, and sector count. A repeated EBR LBA is a loop and an error.
/// At most [`Limits::max_partition_entries`] EBR sectors are processed.
///
/// # Errors
///
/// Returns an invalid-argument error if `extended` is not an MBR extended
/// partition, a malformed-image error for truncated or inconsistent EBRs,
/// loops, or out-of-range links, a limit error when the chain limit is
/// reached, and an I/O error if the device fails.
pub fn parse_chain<D: BlockDevice + ?Sized>(
    device: &D,
    extended: &Partition,
    limits: &Limits,
) -> Result<Vec<Partition>> {
    let (base, end) = extended_range(extended)?;

    let block_size = device.block_size();
    if block_size == 0 {
        return Err(Error::invalid_argument("block size must be non-zero"));
    }

    let mut visited: Vec<u64> = Vec::new();
    let mut partitions: Vec<Partition> = Vec::new();
    let mut next_index = 5_u64;
    let mut current = base;
    let mut steps = 0_u64;

    loop {
        let offset = sector_offset(current, block_size)?;

        if visited.contains(&current) {
            return Err(Error::malformed_at(
                "parsing EBR chain",
                offset,
                "EBR chain loop detected",
            ));
        }
        if steps >= limits.max_partition_entries {
            return Err(Error::limit_exceeded(
                "max_partition_entries",
                limits.max_partition_entries.saturating_add(1),
                limits.max_partition_entries,
            ));
        }
        if current < base || current >= end {
            return Err(Error::malformed_at(
                "parsing EBR chain",
                offset,
                "EBR LBA is outside the extended partition",
            ));
        }
        if current >= device.block_count() {
            return Err(Error::malformed_at(
                "parsing EBR chain",
                offset,
                "EBR LBA is outside the device",
            ));
        }

        visited.push(current);
        steps += 1;

        let sector = mbr::read_sector(device, offset, "parsing EBR")?;
        mbr::check_boot_signature(&sector, offset, "parsing EBR")?;

        let logical = RawEntry::read(&sector, 0);
        if logical.type_code != 0 {
            let index = next_logical_index(&mut next_index)?;
            partitions.push(logical_partition(logical, index, current, offset)?);
        }

        let Some(next) = linked_ebr(base, RawEntry::read(&sector, 1), offset)? else {
            break;
        };
        current = next;
    }

    Ok(partitions)
}

fn sector_offset(lba: u64, block_size: u32) -> Result<u64> {
    lba.checked_mul(u64::from(block_size))
        .ok_or_else(|| Error::malformed("parsing EBR chain", "EBR byte offset overflows u64"))
}

fn extended_range(extended: &Partition) -> Result<(u64, u64)> {
    if extended.scheme != PartitionScheme::Mbr {
        return Err(Error::invalid_argument(
            "extended partition must use the MBR scheme",
        ));
    }
    match extended.type_id {
        PartitionType::Mbr(type_code) if mbr::is_extended_type(type_code) => {}
        _ => {
            return Err(Error::invalid_argument(
                "partition is not an extended MBR partition",
            ));
        }
    }
    if extended.sector_count == 0 {
        return Err(Error::malformed(
            "parsing EBR chain",
            "extended partition has zero sectors",
        ));
    }
    let end = extended
        .start_lba
        .checked_add(extended.sector_count)
        .ok_or_else(|| {
            Error::malformed(
                "parsing EBR chain",
                "extended partition range overflows u64",
            )
        })?;
    Ok((extended.start_lba, end))
}

fn next_logical_index(next_index: &mut u64) -> Result<u32> {
    let index = u32::try_from(*next_index).map_err(|_| {
        Error::limit_exceeded(
            "max_partition_entries",
            *next_index,
            u64::from(u32::MAX - 4),
        )
    })?;
    *next_index += 1;
    Ok(index)
}

fn logical_partition(entry: RawEntry, index: u32, ebr_lba: u64, offset: u64) -> Result<Partition> {
    let mut partition = entry.into_partition(index);
    partition.start_lba = ebr_lba
        .checked_add(u64::from(entry.start_lba))
        .ok_or_else(|| {
            Error::malformed_at("parsing EBR", offset, "logical partition LBA overflows u64")
        })?;
    Ok(partition)
}

fn linked_ebr(base: u64, link: RawEntry, offset: u64) -> Result<Option<u64>> {
    if link.type_code == 0 || link.start_lba == 0 || link.sector_count == 0 {
        return Ok(None);
    }
    if !mbr::is_extended_type(link.type_code) {
        return Err(Error::malformed_at(
            "parsing EBR",
            offset,
            "link entry is not an extended partition",
        ));
    }
    let next = base
        .checked_add(u64::from(link.start_lba))
        .ok_or_else(|| Error::malformed_at("parsing EBR", offset, "next EBR LBA overflows u64"))?;
    Ok(Some(next))
}

#[cfg(test)]
mod tests {
    use crate::containers::RawImage;
    use crate::error::Error;
    use crate::limits::Limits;
    use crate::partition::{Partition, PartitionScheme, PartitionType};

    use super::parse_chain;

    const SECTOR: usize = 512;

    fn write_entry(sector: &mut [u8], slot: usize, type_code: u8, start: u32, count: u32) {
        let offset = 446 + slot * 16;
        sector[offset + 4] = type_code;
        sector[offset + 8..offset + 12].copy_from_slice(&start.to_le_bytes());
        sector[offset + 12..offset + 16].copy_from_slice(&count.to_le_bytes());
    }

    fn write_ebr(
        disk: &mut [u8],
        lba: u64,
        sector_size: usize,
        logical: (u8, u32, u32),
        link: Option<(u8, u32, u32)>,
    ) {
        let offset = usize::try_from(lba).unwrap() * sector_size;
        let sector = &mut disk[offset..offset + SECTOR];
        write_entry(sector, 0, logical.0, logical.1, logical.2);
        if let Some(link) = link {
            write_entry(sector, 1, link.0, link.1, link.2);
        }
        sector[510] = 0x55;
        sector[511] = 0xAA;
    }

    fn extended(start: u64, count: u64) -> Partition {
        Partition {
            scheme: PartitionScheme::Mbr,
            index: 1,
            start_lba: start,
            sector_count: count,
            type_id: PartitionType::Mbr(0x0F),
            name: None,
            unique_id: None,
            attributes: 0,
            flags: 0,
        }
    }

    #[test]
    fn follows_chain_and_numbers_logicals() {
        let mut disk = vec![0_u8; 8 * SECTOR];
        write_ebr(&mut disk, 1, SECTOR, (0x83, 1, 10), Some((0x0F, 1, 100)));
        write_ebr(&mut disk, 2, SECTOR, (0x83, 2, 20), Some((0x0F, 3, 100)));
        write_ebr(&mut disk, 4, SECTOR, (0x83, 3, 30), None);

        let device = RawImage::new(disk.as_slice());
        let partitions = parse_chain(&device, &extended(1, 7), &Limits::default()).unwrap();

        assert_eq!(partitions.len(), 3);
        assert_eq!(partitions[0].index, 5);
        assert_eq!(partitions[0].start_lba, 2);
        assert_eq!(partitions[0].sector_count, 10);
        assert_eq!(partitions[1].index, 6);
        assert_eq!(partitions[1].start_lba, 4);
        assert_eq!(partitions[2].index, 7);
        assert_eq!(partitions[2].start_lba, 7);
    }

    #[test]
    fn detects_loops() {
        let mut disk = vec![0_u8; 4 * SECTOR];
        write_ebr(&mut disk, 1, SECTOR, (0x83, 1, 1), Some((0x0F, 1, 100)));
        write_ebr(&mut disk, 2, SECTOR, (0x83, 1, 1), Some((0x0F, 1, 100)));

        let device = RawImage::new(disk.as_slice());
        let error = parse_chain(&device, &extended(1, 3), &Limits::default()).unwrap_err();
        match error {
            Error::MalformedImage { offset, .. } => assert_eq!(offset, Some(2 * SECTOR as u64)),
            other => panic!("expected malformed image, got {other:?}"),
        }
    }

    #[test]
    fn enforces_entry_limit() {
        let mut disk = vec![0_u8; 8 * SECTOR];
        write_ebr(&mut disk, 1, SECTOR, (0x83, 1, 1), Some((0x0F, 1, 100)));
        write_ebr(&mut disk, 2, SECTOR, (0x83, 1, 1), Some((0x0F, 2, 100)));
        write_ebr(&mut disk, 3, SECTOR, (0x83, 1, 1), Some((0x0F, 3, 100)));
        write_ebr(&mut disk, 4, SECTOR, (0x83, 1, 1), None);

        let limits = Limits {
            max_partition_entries: 2,
            ..Limits::default()
        };
        let device = RawImage::new(disk.as_slice());
        let error = parse_chain(&device, &extended(1, 7), &limits).unwrap_err();
        match error {
            Error::LimitExceeded {
                limit,
                requested,
                allowed,
            } => {
                assert_eq!(limit, "max_partition_entries");
                assert_eq!(requested, 3);
                assert_eq!(allowed, 2);
            }
            other => panic!("expected limit error, got {other:?}"),
        }
    }

    #[test]
    fn rejects_link_outside_extended_partition() {
        let mut disk = vec![0_u8; 8 * SECTOR];
        write_ebr(&mut disk, 1, SECTOR, (0x83, 1, 1), Some((0x0F, 10, 100)));

        let device = RawImage::new(disk.as_slice());
        let error = parse_chain(&device, &extended(1, 4), &Limits::default()).unwrap_err();
        match error {
            Error::MalformedImage { offset, .. } => assert_eq!(offset, Some(11 * SECTOR as u64)),
            other => panic!("expected malformed image, got {other:?}"),
        }
    }

    #[test]
    fn rejects_missing_ebr_signature() {
        let mut disk = vec![0_u8; 4 * SECTOR];
        write_ebr(&mut disk, 1, SECTOR, (0x83, 1, 1), None);
        disk[SECTOR + 510] = 0;
        disk[SECTOR + 511] = 0;

        let device = RawImage::new(disk.as_slice());
        let error = parse_chain(&device, &extended(1, 3), &Limits::default()).unwrap_err();
        match error {
            Error::MalformedImage { offset, .. } => {
                assert_eq!(offset, Some(SECTOR as u64 + 510));
            }
            other => panic!("expected malformed image, got {other:?}"),
        }
    }

    #[test]
    fn rejects_non_extended_partition() {
        let disk = vec![0_u8; 4 * SECTOR];
        let device = RawImage::new(disk.as_slice());
        let mut partition = extended(1, 3);
        partition.type_id = PartitionType::Mbr(0x83);

        let error = parse_chain(&device, &partition, &Limits::default()).unwrap_err();
        assert!(matches!(error, Error::InvalidArgument { .. }));
    }

    #[test]
    fn rejects_zero_sector_extended_partition() {
        let disk = vec![0_u8; 4 * SECTOR];
        let device = RawImage::new(disk.as_slice());

        let error = parse_chain(&device, &extended(1, 0), &Limits::default()).unwrap_err();
        assert!(matches!(error, Error::MalformedImage { .. }));
    }

    #[test]
    fn uses_device_block_size_for_lba_translation() {
        let mut disk = vec![0_u8; 4 * 4096];
        write_ebr(&mut disk, 1, 4096, (0x83, 1, 2), None);

        let device = RawImage::with_block_size(disk.as_slice(), 4096).unwrap();
        let partitions = parse_chain(&device, &extended(1, 3), &Limits::default()).unwrap();

        assert_eq!(partitions.len(), 1);
        assert_eq!(partitions[0].start_lba, 2);
    }

    #[test]
    #[allow(clippy::assert_is_empty)] // emptiness is the assertion
    fn handles_empty_chain() {
        let mut disk = vec![0_u8; 4 * SECTOR];
        write_ebr(&mut disk, 1, SECTOR, (0, 0, 0), None);

        let device = RawImage::new(disk.as_slice());
        let partitions = parse_chain(&device, &extended(1, 3), &Limits::default()).unwrap();
        assert!(partitions.is_empty());
    }
}
