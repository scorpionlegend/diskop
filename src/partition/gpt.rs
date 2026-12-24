//! GUID Partition Table header parsing.
//!
//! A GPT header lives at LBA 1 (primary) or the last LBA (backup) and starts
//! with the `EFI PART` signature. All fields are little-endian. The header
//! records the disk GUID, the usable LBA range, and the location, count, size,
//! and CRC of the partition entry array.
//!
//! [`GptHeader::parse`] validates the signature, the header-size bounds, and
//! the entry geometry. CRC validation and primary/backup consistency belong to
//! later GPT steps.

use crate::block::BlockDevice;
use crate::error::{Error, Result};
use crate::limits::Limits;

use super::{Guid, Partition, PartitionScheme, PartitionType};

const HEADER_LEN: usize = 92;
const HEADER_MIN_SIZE: u32 = 92;
const MIN_ENTRY_SIZE: u32 = 128;
const SIGNATURE: &[u8; 8] = b"EFI PART";

const OFFSET_REVISION: usize = 8;
const OFFSET_HEADER_SIZE: usize = 12;
const OFFSET_HEADER_CRC32: usize = 16;
const OFFSET_CURRENT_LBA: usize = 24;
const OFFSET_ALTERNATE_LBA: usize = 32;
const OFFSET_FIRST_USABLE_LBA: usize = 40;
const OFFSET_LAST_USABLE_LBA: usize = 48;
const OFFSET_DISK_GUID: usize = 56;
const OFFSET_ENTRY_ARRAY_LBA: usize = 72;
const OFFSET_ENTRY_COUNT: usize = 80;
const OFFSET_ENTRY_SIZE: usize = 84;
const OFFSET_ENTRY_ARRAY_CRC32: usize = 88;

/// A parsed GPT header.
///
/// The struct is non-exhaustive: read fields directly; construction is
/// reserved for the library.
///
/// Only revision 1.0 (`0x0001_0000`) is defined by the UEFI specification; the
/// raw value is exposed so callers can decide how to handle others.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct GptHeader {
    /// Header revision, `0x0001_0000` for GPT 1.0.
    pub revision: u32,
    /// Header size in bytes, including the fields covered by the CRC.
    pub header_size: u32,
    /// CRC32 of the header with this field treated as zero.
    pub header_crc32: u32,
    /// LBA of this header.
    pub current_lba: u64,
    /// LBA of the other (backup) header.
    pub alternate_lba: u64,
    /// First LBA usable for partitions.
    pub first_usable_lba: u64,
    /// Last LBA usable for partitions.
    pub last_usable_lba: u64,
    /// Disk GUID.
    pub disk_guid: Guid,
    /// First LBA of the partition entry array.
    pub entry_array_lba: u64,
    /// Number of partition entries.
    pub entry_count: u32,
    /// Size in bytes of each partition entry.
    pub entry_size: u32,
    /// CRC32 of the partition entry array.
    pub entry_array_crc32: u32,
}

/// Status of one GPT header location.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GptHeaderStatus {
    /// A structurally valid header was recovered at this LBA.
    Valid(GptHeader),
    /// The header was damaged or could not be parsed.
    Damaged(String),
}

/// Which header was chosen for recovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GptHeaderSource {
    /// The primary header at LBA 1.
    Primary,
    /// The backup header at the last device LBA.
    Backup,
}

/// Consistency between the primary and backup GPT headers.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GptConsistency {
    /// Both headers were valid and consistent.
    Consistent,
    /// Primary was damaged; the backup was used.
    PrimaryDamaged,
    /// Primary was used; the backup was damaged.
    BackupDamaged,
    /// Both headers were damaged.
    BothDamaged,
    /// Both headers were valid but disagreed on identity or layout fields.
    Conflicting,
}

/// Result of recovering GPT headers from a disk.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct GptRecovery {
    /// The selected header.
    pub header: GptHeader,
    /// Which header supplied the selected result.
    pub source: GptHeaderSource,
    /// Overall primary/backup consistency.
    pub consistency: GptConsistency,
    /// Primary-header status at LBA 1.
    pub primary: GptHeaderStatus,
    /// Backup-header status at the last LBA.
    pub backup: GptHeaderStatus,
}

impl GptHeader {
    /// Recovers a GPT header using the primary and backup locations.
    ///
    /// The primary header is preferred. The backup header is used only when
    /// the primary is unusable. Both headers are always inspected when
    /// possible, and the result reports whether they were consistent or
    /// conflicting.
    ///
    /// # Errors
    ///
    /// Returns `MalformedImage` if neither header can be parsed, with both
    /// reasons in the message. Returns `InvalidArgument` if the device has
    /// fewer than two blocks or no block size.
    pub fn recover<D: BlockDevice + ?Sized>(device: &D, limits: &Limits) -> Result<GptRecovery> {
        let block_size = device.block_size();
        if block_size == 0 {
            return Err(Error::invalid_argument("block size must be non-zero"));
        }
        let last_lba = device.block_count().checked_sub(1).ok_or_else(|| {
            Error::invalid_argument("GPT device must contain at least two blocks")
        })?;
        if last_lba < 1 {
            return Err(Error::invalid_argument(
                "GPT device must contain at least two blocks",
            ));
        }

        let primary = match Self::parse(device, 1, limits) {
            Ok(header) => GptHeaderStatus::Valid(header),
            Err(error) => GptHeaderStatus::Damaged(error.to_string()),
        };
        let backup = match Self::parse(device, last_lba, limits) {
            Ok(header) => GptHeaderStatus::Valid(header),
            Err(error) => GptHeaderStatus::Damaged(error.to_string()),
        };

        match (&primary, &backup) {
            (GptHeaderStatus::Valid(primary_header), GptHeaderStatus::Valid(backup_header)) => {
                let consistent = headers_consistent(primary_header, backup_header, last_lba);
                if consistent {
                    Ok(GptRecovery {
                        header: primary_header.clone(),
                        source: GptHeaderSource::Primary,
                        consistency: GptConsistency::Consistent,
                        primary,
                        backup,
                    })
                } else {
                    Ok(GptRecovery {
                        header: primary_header.clone(),
                        source: GptHeaderSource::Primary,
                        consistency: GptConsistency::Conflicting,
                        primary,
                        backup,
                    })
                }
            }
            (GptHeaderStatus::Valid(header), GptHeaderStatus::Damaged(_)) => Ok(GptRecovery {
                header: header.clone(),
                source: GptHeaderSource::Primary,
                consistency: GptConsistency::BackupDamaged,
                primary,
                backup,
            }),
            (GptHeaderStatus::Damaged(_), GptHeaderStatus::Valid(header)) => Ok(GptRecovery {
                header: header.clone(),
                source: GptHeaderSource::Backup,
                consistency: GptConsistency::PrimaryDamaged,
                primary,
                backup,
            }),
            (GptHeaderStatus::Damaged(primary_reason), GptHeaderStatus::Damaged(backup_reason)) => {
                Err(Error::malformed(
                    "recovering GPT headers",
                    format!(
                        "both GPT headers are damaged; primary: {primary_reason}; backup: {backup_reason}"
                    ),
                ))
            }
        }
    }
    /// Parses the GPT header at `lba` of `device`.
    ///
    /// `lba` is usually 1 for the primary header or the last LBA for the
    /// backup. The header must fit in one logical block.
    ///
    /// # Errors
    ///
    /// Returns a malformed-image error for an out-of-range LBA, a truncated
    /// header, a missing `EFI PART` signature, an invalid header size, or an
    /// invalid entry size. Returns a limit error when the header or entry
    /// array exceeds `max_metadata_bytes` or the entry count exceeds
    /// `max_partition_entries`. Returns an I/O error if the device fails.
    pub fn parse<D: BlockDevice + ?Sized>(device: &D, lba: u64, limits: &Limits) -> Result<Self> {
        let (bytes, offset) = read_header(device, lba, limits)?;
        let header = Self::from_bytes(&bytes);
        validate_entry_geometry(&header, offset, limits)?;
        Ok(header)
    }

    /// Converts the usable partition range to a byte range.
    #[must_use]
    pub fn usable_byte_range(&self, sector_size: u32) -> Option<std::ops::Range<u64>> {
        if sector_size == 0 {
            return None;
        }
        let sector_size = u64::from(sector_size);
        let start = self.first_usable_lba.checked_mul(sector_size)?;
        let end = self
            .last_usable_lba
            .checked_add(1)?
            .checked_mul(sector_size)?;
        Some(start..end)
    }

    /// Returns the size of the partition entry array in bytes.
    #[must_use]
    pub fn entry_array_bytes(&self) -> Option<u64> {
        u64::from(self.entry_count).checked_mul(u64::from(self.entry_size))
    }

    /// Parses the partition entry array described by this header.
    ///
    /// Empty entries (all-zero type GUID) are skipped. Returned partitions
    /// are numbered from 1 in entry order and carry the GPT type and unique
    /// GUIDs, absolute LBA range, attributes, and UTF-16 name.
    ///
    /// # Errors
    ///
    /// Returns a malformed-image error for an out-of-range entry array,
    /// truncated entries, or an invalid LBA range, a limit error if the
    /// geometry exceeds `Limits`, and an I/O error if the device fails.
    pub fn parse_entries<D: BlockDevice + ?Sized>(
        &self,
        device: &D,
        limits: &Limits,
    ) -> Result<Vec<Partition>> {
        validate_entry_array_geometry(self, limits)?;
        if self.entry_count == 0 {
            return Ok(Vec::new());
        }

        let entry_size = usize::try_from(self.entry_size).map_err(|_| {
            Error::limit_exceeded(
                "max_allocation_bytes",
                u64::from(self.entry_size),
                limits.max_allocation_bytes,
            )
        })?;
        let block_size = require_block_size(device)?;
        let base = entry_array_base(self, device, block_size)?;
        let entry_array_bytes = u64::from(self.entry_count)
            .checked_mul(u64::from(self.entry_size))
            .ok_or_else(|| {
                Error::malformed("parsing GPT entries", "GPT entry array size overflows u64")
            })?;
        let array = read_entry_array(device, base, entry_array_bytes, limits)?;

        validate_entry_array_crc(self, base, &array)?;
        parse_entry_array(self, &array, base, entry_size)
    }

    fn from_bytes(bytes: &[u8; HEADER_LEN]) -> Self {
        Self {
            revision: u32_at(bytes, OFFSET_REVISION),
            header_size: u32_at(bytes, OFFSET_HEADER_SIZE),
            header_crc32: u32_at(bytes, OFFSET_HEADER_CRC32),
            current_lba: u64_at(bytes, OFFSET_CURRENT_LBA),
            alternate_lba: u64_at(bytes, OFFSET_ALTERNATE_LBA),
            first_usable_lba: u64_at(bytes, OFFSET_FIRST_USABLE_LBA),
            last_usable_lba: u64_at(bytes, OFFSET_LAST_USABLE_LBA),
            disk_guid: guid_at(bytes, OFFSET_DISK_GUID),
            entry_array_lba: u64_at(bytes, OFFSET_ENTRY_ARRAY_LBA),
            entry_count: u32_at(bytes, OFFSET_ENTRY_COUNT),
            entry_size: u32_at(bytes, OFFSET_ENTRY_SIZE),
            entry_array_crc32: u32_at(bytes, OFFSET_ENTRY_ARRAY_CRC32),
        }
    }
}

fn read_header<D: BlockDevice + ?Sized>(
    device: &D,
    lba: u64,
    limits: &Limits,
) -> Result<([u8; HEADER_LEN], u64)> {
    let block_size = device.block_size();
    if block_size == 0 {
        return Err(Error::invalid_argument("block size must be non-zero"));
    }
    if lba >= device.block_count() {
        return Err(Error::malformed_at(
            "parsing GPT header",
            lba.saturating_mul(u64::from(block_size)),
            "GPT header LBA is outside the device",
        ));
    }
    let offset = lba
        .checked_mul(u64::from(block_size))
        .ok_or_else(|| Error::malformed("parsing GPT header", "GPT header offset overflows u64"))?;
    if offset
        .checked_add(u64::try_from(HEADER_LEN).unwrap_or(u64::MAX))
        .is_none()
    {
        return Err(Error::malformed_at(
            "parsing GPT header",
            offset,
            "GPT header offset overflows u64",
        ));
    }

    let mut bytes = [0_u8; HEADER_LEN];
    match device.read_exact_at(offset, &mut bytes) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Err(Error::malformed_at(
                "parsing GPT header",
                offset,
                "GPT header is truncated",
            ));
        }
        Err(error) => return Err(Error::io_at("reading GPT header", offset, error)),
    }

    if &bytes[..SIGNATURE.len()] != SIGNATURE {
        return Err(Error::malformed_at(
            "parsing GPT header",
            offset,
            "missing EFI PART signature",
        ));
    }

    let header_size = u32_at(&bytes, OFFSET_HEADER_SIZE);
    if header_size < HEADER_MIN_SIZE {
        return Err(Error::malformed_at(
            "parsing GPT header",
            offset.saturating_add(OFFSET_HEADER_SIZE as u64),
            "GPT header size is smaller than 92 bytes",
        ));
    }
    if header_size > block_size {
        return Err(Error::malformed_at(
            "parsing GPT header",
            offset.saturating_add(OFFSET_HEADER_SIZE as u64),
            "GPT header size exceeds the logical block size",
        ));
    }
    if u64::from(header_size) > limits.max_metadata_bytes {
        return Err(Error::limit_exceeded(
            "max_metadata_bytes",
            u64::from(header_size),
            limits.max_metadata_bytes,
        ));
    }

    let header_size_usize = usize::try_from(header_size).map_err(|_| {
        Error::malformed_at(
            "parsing GPT header",
            offset,
            "GPT header size does not fit in usize",
        )
    })?;
    let mut header_for_crc = vec![0_u8; header_size_usize];
    match device.read_exact_at(offset, &mut header_for_crc) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Err(Error::malformed_at(
                "parsing GPT header",
                offset,
                "GPT header is truncated",
            ));
        }
        Err(error) => return Err(Error::io_at("reading GPT header", offset, error)),
    }
    let stored_header_crc = u32_at(&header_for_crc, OFFSET_HEADER_CRC32);
    header_for_crc[OFFSET_HEADER_CRC32..OFFSET_HEADER_CRC32 + 4].fill(0);
    let calculated_header_crc = crc32_ieee(&header_for_crc);
    if calculated_header_crc != stored_header_crc {
        return Err(Error::malformed_at(
            "parsing GPT header",
            offset.saturating_add(OFFSET_HEADER_CRC32 as u64),
            "GPT header CRC32 mismatch",
        ));
    }

    Ok((bytes, offset))
}

fn validate_entry_geometry(header: &GptHeader, offset: u64, limits: &Limits) -> Result<()> {
    if header.entry_size < MIN_ENTRY_SIZE || header.entry_size % MIN_ENTRY_SIZE != 0 {
        return Err(Error::malformed_at(
            "parsing GPT header",
            offset.saturating_add(OFFSET_ENTRY_SIZE as u64),
            "GPT entry size must be a multiple of 128 bytes",
        ));
    }
    if u64::from(header.entry_count) > limits.max_partition_entries {
        return Err(Error::limit_exceeded(
            "max_partition_entries",
            u64::from(header.entry_count),
            limits.max_partition_entries,
        ));
    }
    let entry_array_bytes = header.entry_array_bytes().ok_or_else(|| {
        Error::malformed_at(
            "parsing GPT header",
            offset,
            "GPT entry array size overflows u64",
        )
    })?;
    if entry_array_bytes > limits.max_metadata_bytes {
        return Err(Error::limit_exceeded(
            "max_metadata_bytes",
            entry_array_bytes,
            limits.max_metadata_bytes,
        ));
    }
    Ok(())
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

fn guid_at(bytes: &[u8], offset: usize) -> Guid {
    let mut raw = [0_u8; 16];
    raw.copy_from_slice(&bytes[offset..offset + 16]);
    Guid::from_efi_bytes(raw)
}

/// Calculates CRC32 using the GPT standard (IEEE 802.3) polynomial.
///
/// This is an internal Pure Rust implementation with no dependencies.
fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = 0_u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    crc ^ 0xFFFF_FFFF
}

fn headers_consistent(primary: &GptHeader, backup: &GptHeader, last_lba: u64) -> bool {
    primary.revision == backup.revision
        && primary.disk_guid == backup.disk_guid
        && primary.first_usable_lba == backup.first_usable_lba
        && primary.last_usable_lba == backup.last_usable_lba
        && primary.entry_count == backup.entry_count
        && primary.entry_size == backup.entry_size
        && primary.entry_array_crc32 == backup.entry_array_crc32
        && primary.current_lba == 1
        && primary.alternate_lba == last_lba
        && backup.current_lba == last_lba
        && backup.alternate_lba == 1
}

fn validate_entry_array_geometry(header: &GptHeader, limits: &Limits) -> Result<()> {
    let entry_size = u64::from(header.entry_size);
    if entry_size > limits.max_allocation_bytes {
        return Err(Error::limit_exceeded(
            "max_allocation_bytes",
            entry_size,
            limits.max_allocation_bytes,
        ));
    }
    let entry_count = u64::from(header.entry_count);
    if entry_count > limits.max_partition_entries {
        return Err(Error::limit_exceeded(
            "max_partition_entries",
            entry_count,
            limits.max_partition_entries,
        ));
    }
    let entry_array_bytes = entry_count.checked_mul(entry_size).ok_or_else(|| {
        Error::malformed("parsing GPT entries", "GPT entry array size overflows u64")
    })?;
    if entry_array_bytes > limits.max_metadata_bytes {
        return Err(Error::limit_exceeded(
            "max_metadata_bytes",
            entry_array_bytes,
            limits.max_metadata_bytes,
        ));
    }
    Ok(())
}

fn require_block_size<D: BlockDevice + ?Sized>(device: &D) -> Result<u32> {
    let block_size = device.block_size();
    if block_size == 0 {
        return Err(Error::invalid_argument("block size must be non-zero"));
    }
    Ok(block_size)
}

fn entry_array_base<D: BlockDevice + ?Sized>(
    header: &GptHeader,
    device: &D,
    block_size: u32,
) -> Result<u64> {
    if header.entry_array_lba >= device.block_count() {
        return Err(Error::malformed_at(
            "parsing GPT entries",
            header.entry_array_lba.saturating_mul(u64::from(block_size)),
            "GPT entry array LBA is outside the device",
        ));
    }
    header
        .entry_array_lba
        .checked_mul(u64::from(block_size))
        .ok_or_else(|| {
            Error::malformed(
                "parsing GPT entries",
                "GPT entry array offset overflows u64",
            )
        })
}

fn read_entry_array<D: BlockDevice + ?Sized>(
    device: &D,
    base: u64,
    bytes: u64,
    limits: &Limits,
) -> Result<Vec<u8>> {
    let array_len = usize::try_from(bytes).map_err(|_| {
        Error::limit_exceeded("max_metadata_bytes", bytes, limits.max_metadata_bytes)
    })?;
    let mut array = vec![0_u8; array_len];
    match device.read_exact_at(base, &mut array) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Err(Error::malformed_at(
                "parsing GPT entries",
                base,
                "GPT entry array is truncated",
            ));
        }
        Err(error) => return Err(Error::io_at("reading GPT entry array", base, error)),
    }
    Ok(array)
}

fn validate_entry_array_crc(header: &GptHeader, base: u64, array: &[u8]) -> Result<()> {
    let calculated = crc32_ieee(array);
    if calculated != header.entry_array_crc32 {
        return Err(Error::malformed_at(
            "parsing GPT entries",
            base,
            "GPT entry-array CRC32 mismatch",
        ));
    }
    Ok(())
}

fn parse_entry_array(
    header: &GptHeader,
    array: &[u8],
    base: u64,
    entry_size: usize,
) -> Result<Vec<Partition>> {
    let mut partitions = Vec::new();
    for entry_index in 0..header.entry_count {
        let delta = u64::from(entry_index)
            .checked_mul(u64::from(header.entry_size))
            .ok_or_else(|| {
                Error::malformed("parsing GPT entries", "GPT entry offset overflows u64")
            })?;
        let array_offset = usize::try_from(delta).map_err(|_| {
            Error::malformed(
                "parsing GPT entries",
                "GPT entry offset does not fit in usize",
            )
        })?;
        let end = array_offset.checked_add(entry_size).ok_or_else(|| {
            Error::malformed("parsing GPT entries", "GPT entry end overflows usize")
        })?;
        let entry = array.get(array_offset..end).ok_or_else(|| {
            Error::malformed(
                "parsing GPT entries",
                "GPT entry is outside the entry array",
            )
        })?;
        let offset = base.checked_add(delta).ok_or_else(|| {
            Error::malformed("parsing GPT entries", "GPT entry offset overflows u64")
        })?;
        if let Some(partition) = parse_entry(entry_index, entry, offset)? {
            partitions.push(partition);
        }
    }
    Ok(partitions)
}

fn parse_entry(index: u32, entry: &[u8], offset: u64) -> Result<Option<Partition>> {
    let fields = entry.get(..128).ok_or_else(|| {
        Error::malformed_at(
            "parsing GPT entry",
            offset,
            "GPT entry is smaller than 128 bytes",
        )
    })?;

    let type_guid = guid_at(fields, 0);
    if type_guid == Guid::NIL {
        return Ok(None);
    }
    let unique_guid = guid_at(fields, 16);
    let first_lba = u64_at(fields, 32);
    let last_lba = u64_at(fields, 40);
    let attributes = u64_at(fields, 48);
    let name = decode_name(&fields[56..128]);
    let sector_count = last_lba
        .checked_sub(first_lba)
        .and_then(|count| count.checked_add(1))
        .ok_or_else(|| {
            Error::malformed_at(
                "parsing GPT entry",
                offset,
                "GPT entry LBA range is invalid",
            )
        })?;
    let index = index.checked_add(1).ok_or_else(|| {
        Error::malformed_at("parsing GPT entry", offset, "GPT entry index overflows u32")
    })?;

    Ok(Some(Partition {
        scheme: PartitionScheme::Gpt,
        index,
        start_lba: first_lba,
        sector_count,
        type_id: PartitionType::Gpt(type_guid),
        name,
        unique_id: Some(unique_guid),
        attributes,
        flags: 0,
    }))
}

fn decode_name(bytes: &[u8]) -> Option<String> {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
        .take_while(|&unit| unit != 0)
        .collect();
    if units.is_empty() {
        return None;
    }
    let name = String::from_utf16_lossy(&units);
    if name.is_empty() { None } else { Some(name) }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::{GptConsistency, GptHeader, GptHeaderSource, GptHeaderStatus, crc32_ieee};
    use crate::block::BlockDevice;
    use crate::containers::RawImage;
    use crate::error::Error;
    use crate::io::ReadAt;
    use crate::limits::Limits;
    use crate::partition::{Guid, Partition, PartitionScheme, PartitionType};

    fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn header_device(lba: u64, block_size: usize) -> Vec<u8> {
        let mut data = vec![0_u8; block_size * 4];
        let offset = usize::try_from(lba).unwrap() * block_size;
        let header = &mut data[offset..offset + 92];

        header[..8].copy_from_slice(b"EFI PART");
        write_u32(header, 8, 0x0001_0000);
        write_u32(header, 12, 92);
        write_u32(header, 16, 0);
        write_u64(header, 24, lba);
        write_u64(header, 32, 3);
        write_u64(header, 40, 34);
        write_u64(header, 48, 100);
        header[56..72].copy_from_slice(&[0x11; 16]);
        write_u64(header, 72, 2);
        write_u32(header, 80, 4);
        write_u32(header, 84, 128);
        write_u32(header, 88, 0);

        let header_crc = crc32_ieee(header);
        write_u32(header, 16, header_crc);

        let entry_array = &mut data[2 * block_size..2 * block_size + 4 * 128];
        let entry_array_crc = crc32_ieee(entry_array);
        let header = &mut data[offset..offset + 92];
        write_u32(header, 88, entry_array_crc);
        write_u32(header, 16, 0);
        let header_crc = crc32_ieee(header);
        write_u32(header, 16, header_crc);

        data
    }

    fn parse(data: Vec<u8>) -> GptHeader {
        let device = RawImage::new(data);
        GptHeader::parse(&device, 1, &Limits::default()).unwrap()
    }

    #[test]
    fn parses_all_header_fields() {
        let header = parse(header_device(1, 512));

        assert_eq!(header.revision, 0x0001_0000);
        assert_eq!(header.header_size, 92);
        assert_ne!(header.header_crc32, 0);
        assert_eq!(header.current_lba, 1);
        assert_eq!(header.alternate_lba, 3);
        assert_eq!(header.first_usable_lba, 34);
        assert_eq!(header.last_usable_lba, 100);
        assert_eq!(header.disk_guid, Guid::from_efi_bytes([0x11; 16]));
        assert_eq!(header.entry_array_lba, 2);
        assert_eq!(header.entry_count, 4);
        assert_eq!(header.entry_size, 128);
        assert_ne!(header.entry_array_crc32, 0);
        assert_eq!(header.entry_array_bytes(), Some(512));
    }

    #[test]
    fn logical_sector_size_does_not_affect_partition_extents() {
        for block_size in [512_u32, 4096] {
            let data = header_device(1, block_size as usize);
            let data_len = data.len();
            let device = RawImage::with_block_size(data.as_slice(), block_size).unwrap();

            let header = GptHeader::parse(&device, 1, &Limits::default()).unwrap();
            assert_eq!(header.entry_array_lba, 2);
            assert_eq!(
                header.entry_array_lba * u64::from(block_size),
                2 * u64::from(block_size)
            );
            assert_eq!(
                device.block_count(),
                u64::try_from(data_len).unwrap() / u64::from(block_size)
            );
            assert_eq!(
                header.usable_byte_range(block_size).unwrap(),
                34 * u64::from(block_size)..101 * u64::from(block_size)
            );
        }
    }

    #[test]
    fn supports_4k_logical_blocks() {
        let data = header_device(1, 4096);
        let device = RawImage::with_block_size(data, 4096).unwrap();
        let header = GptHeader::parse(&device, 1, &Limits::default()).unwrap();
        assert_eq!(header.current_lba, 1);
        assert_eq!(header.entry_count, 4);
    }

    #[test]
    fn rejects_header_crc_mismatch() {
        let mut data = header_device(1, 512);
        write_u32(&mut data[512..604], 16, 0xDEAD_BEEF);

        let device = RawImage::new(data);
        let error = GptHeader::parse(&device, 1, &Limits::default()).unwrap_err();
        match error {
            Error::MalformedImage { offset, .. } => assert_eq!(offset, Some(528)),
            other => panic!("expected malformed image, got {other:?}"),
        }
    }

    #[test]
    fn rejects_header_smaller_than_minimum() {
        let mut data = header_device(1, 512);
        write_u32(&mut data[512..604], 12, 91);

        let device = RawImage::new(data);
        let error = GptHeader::parse(&device, 1, &Limits::default()).unwrap_err();
        assert!(matches!(error, Error::MalformedImage { .. }));
    }

    #[test]
    fn rejects_header_larger_than_block() {
        let mut data = header_device(1, 512);
        write_u32(&mut data[512..604], 12, 513);

        let device = RawImage::new(data);
        let error = GptHeader::parse(&device, 1, &Limits::default()).unwrap_err();
        assert!(matches!(error, Error::MalformedImage { .. }));
    }

    #[test]
    fn rejects_header_over_metadata_limit() {
        let data = header_device(1, 512);
        let device = RawImage::new(data);
        let limits = Limits {
            max_metadata_bytes: 64,
            ..Limits::default()
        };
        let error = GptHeader::parse(&device, 1, &limits).unwrap_err();
        assert!(matches!(error, Error::LimitExceeded { .. }));
    }

    #[test]
    fn rejects_invalid_entry_size() {
        for size in [0_u32, 64, 129] {
            let mut data = header_device(1, 512);
            write_u32(&mut data[512..604], 84, size);

            let device = RawImage::new(data);
            let error = GptHeader::parse(&device, 1, &Limits::default()).unwrap_err();
            assert!(matches!(error, Error::MalformedImage { .. }));
        }
    }

    #[test]
    fn rejects_entry_count_over_limit() {
        let data = header_device(1, 512);
        let device = RawImage::new(data);
        let limits = Limits {
            max_partition_entries: 2,
            ..Limits::default()
        };
        let error = GptHeader::parse(&device, 1, &limits).unwrap_err();
        assert!(matches!(error, Error::LimitExceeded { .. }));
    }

    #[test]
    fn rejects_entry_array_over_metadata_limit() {
        let data = header_device(1, 512);
        let device = RawImage::new(data);
        let limits = Limits {
            max_metadata_bytes: 256,
            ..Limits::default()
        };
        let error = GptHeader::parse(&device, 1, &limits).unwrap_err();
        assert!(matches!(error, Error::LimitExceeded { .. }));
    }

    #[test]
    fn rejects_lba_outside_device() {
        let data = header_device(1, 512);
        let device = RawImage::new(data);
        let error = GptHeader::parse(&device, 10, &Limits::default()).unwrap_err();
        assert!(matches!(error, Error::MalformedImage { .. }));
    }

    struct Failing;

    impl ReadAt for Failing {
        fn len(&self) -> Option<u64> {
            Some(4096)
        }

        fn read_at(&self, _offset: u64, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"))
        }
    }

    impl BlockDevice for Failing {
        fn block_size(&self) -> u32 {
            512
        }

        fn block_count(&self) -> u64 {
            8
        }
    }

    #[test]
    fn propagates_io_errors() {
        let error = GptHeader::parse(&Failing, 1, &Limits::default()).unwrap_err();
        match error {
            Error::Io { offset, .. } => assert_eq!(offset, Some(512)),
            other => panic!("expected I/O error, got {other:?}"),
        }
    }

    fn write_guid(bytes: &mut [u8], offset: usize, guid: Guid) {
        bytes[offset..offset + 16].copy_from_slice(&guid.to_efi_bytes());
    }

    fn recalculate_crcs(data: &mut [u8], block_size: usize) {
        let header_offset = block_size;
        let entry_array_offset = 2 * block_size;

        let header = &mut data[header_offset..header_offset + 92];
        let entry_count = u32::from_le_bytes([header[80], header[81], header[82], header[83]]);
        let entry_size =
            u32::from_le_bytes([header[84], header[85], header[86], header[87]]) as usize;
        let entry_array_len = usize::try_from(entry_count)
            .unwrap_or(0)
            .saturating_mul(entry_size);
        let entry_array = &mut data[entry_array_offset..entry_array_offset + entry_array_len];
        let entry_array_crc = crc32_ieee(entry_array);

        let header = &mut data[header_offset..header_offset + 92];
        write_u32(header, 88, entry_array_crc);
        write_u32(header, 16, 0);
        let header_crc = crc32_ieee(header);
        write_u32(header, 16, header_crc);
    }

    fn write_entry(
        data: &mut [u8],
        offset: usize,
        type_guid: Guid,
        unique_guid: Guid,
        lba_range: (u64, u64),
        attributes: u64,
        name: &str,
    ) {
        let entry = &mut data[offset..offset + 128];
        write_guid(entry, 0, type_guid);
        write_guid(entry, 16, unique_guid);
        write_u64(entry, 32, lba_range.0);
        write_u64(entry, 40, lba_range.1);
        write_u64(entry, 48, attributes);
        for (index, unit) in name.encode_utf16().take(36).enumerate() {
            entry[56 + index * 2..58 + index * 2].copy_from_slice(&unit.to_le_bytes());
        }
        let block_size = if offset >= 4096 { 4096 } else { 512 };
        recalculate_crcs(data, block_size);
    }

    fn parse_entries(data: Vec<u8>) -> Vec<Partition> {
        let device = RawImage::new(data);
        let header = GptHeader::parse(&device, 1, &Limits::default()).unwrap();
        header.parse_entries(&device, &Limits::default()).unwrap()
    }

    #[test]
    fn parses_gpt_entries() {
        let mut data = header_device(1, 512);
        let type_guid = Guid::from_bytes([0x22; 16]);
        let unique_guid = Guid::from_bytes([0x33; 16]);
        write_entry(
            &mut data,
            1024,
            type_guid,
            unique_guid,
            (40, 49),
            1 << 60,
            "EFI System",
        );

        let partitions = parse_entries(data);
        assert_eq!(partitions.len(), 1);

        let partition = &partitions[0];
        assert_eq!(partition.scheme, PartitionScheme::Gpt);
        assert_eq!(partition.index, 1);
        assert_eq!(partition.start_lba, 40);
        assert_eq!(partition.sector_count, 10);
        assert_eq!(partition.type_id, PartitionType::Gpt(type_guid));
        assert_eq!(partition.unique_id, Some(unique_guid));
        assert_eq!(partition.name.as_deref(), Some("EFI System"));
        assert_eq!(partition.attributes, 1 << 60);
        assert_eq!(partition.flags, 0);
    }

    #[test]
    #[allow(clippy::assert_is_empty)] // emptiness is the assertion
    fn skips_empty_entries() {
        let partitions = parse_entries(header_device(1, 512));
        assert!(partitions.is_empty());
    }

    #[test]
    fn decodes_utf16_names() {
        let mut data = header_device(1, 512);
        write_entry(
            &mut data,
            1024,
            Guid::from_bytes([1; 16]),
            Guid::from_bytes([2; 16]),
            (0, 0),
            0,
            "Tést パーティション",
        );

        let partitions = parse_entries(data);
        assert_eq!(partitions[0].name.as_deref(), Some("Tést パーティション"));
    }

    #[test]
    fn empty_names_become_none() {
        let mut data = header_device(1, 512);
        write_entry(
            &mut data,
            1024,
            Guid::from_bytes([1; 16]),
            Guid::from_bytes([2; 16]),
            (0, 0),
            0,
            "",
        );

        let partitions = parse_entries(data);
        assert_eq!(partitions[0].name, None);
    }

    #[test]
    fn replaces_invalid_utf16_in_names() {
        let mut data = header_device(1, 512);
        write_entry(
            &mut data,
            1024,
            Guid::from_bytes([1; 16]),
            Guid::from_bytes([2; 16]),
            (0, 0),
            0,
            "",
        );
        data[1024 + 56..1024 + 58].copy_from_slice(&0xD800_u16.to_le_bytes());
        recalculate_crcs(&mut data, 512);

        let partitions = parse_entries(data);
        assert_eq!(partitions[0].name.as_deref(), Some("\u{FFFD}"));
    }

    #[test]
    fn rejects_inverted_lba_range() {
        let mut data = header_device(1, 512);
        write_entry(
            &mut data,
            1024,
            Guid::from_bytes([1; 16]),
            Guid::from_bytes([2; 16]),
            (50, 40),
            0,
            "",
        );

        let device = RawImage::new(data);
        let header = GptHeader::parse(&device, 1, &Limits::default()).unwrap();
        let error = header
            .parse_entries(&device, &Limits::default())
            .unwrap_err();
        assert!(matches!(error, Error::MalformedImage { .. }));
    }

    fn make_backup_header(mut data: Vec<u8>, block_size: usize) -> Vec<u8> {
        let last = data.len() / block_size - 1;
        let primary_offset = block_size;
        let header_offset = last * block_size;
        let header_bytes = data[primary_offset..primary_offset + 92].to_vec();
        data[header_offset..header_offset + 92].copy_from_slice(&header_bytes);

        let header = &mut data[header_offset..header_offset + 92];
        write_u64(header, 24, last as u64);
        write_u64(header, 32, 1);
        write_u32(header, 16, 0);
        let crc = crc32_ieee(header);
        write_u32(header, 16, crc);
        data
    }

    #[test]
    fn recovers_consistent_primary_header() {
        let mut data = header_device(1, 512);
        data = make_backup_header(data, 512);
        let device = RawImage::new(data);
        let recovery = GptHeader::recover(&device, &Limits::default()).unwrap();
        assert_eq!(recovery.source, GptHeaderSource::Primary);
        assert_eq!(recovery.consistency, GptConsistency::Consistent);
    }

    #[test]
    fn falls_back_to_backup_when_primary_is_damaged() {
        let mut data = header_device(1, 512);
        data = make_backup_header(data, 512);
        data[512..520].copy_from_slice(b"NOT GPT!");
        let device = RawImage::new(data);
        let recovery = GptHeader::recover(&device, &Limits::default()).unwrap();
        assert_eq!(recovery.source, GptHeaderSource::Backup);
        assert_eq!(recovery.consistency, GptConsistency::PrimaryDamaged);
        assert!(matches!(recovery.primary, GptHeaderStatus::Damaged(_)));
        assert!(matches!(recovery.backup, GptHeaderStatus::Valid(_)));
    }

    #[test]
    fn reports_backup_damaged_when_primary_is_used() {
        let mut data = header_device(1, 512);
        data = make_backup_header(data, 512);
        data[1536..1544].copy_from_slice(b"NOT GPT!");
        let device = RawImage::new(data);
        let recovery = GptHeader::recover(&device, &Limits::default()).unwrap();
        assert_eq!(recovery.source, GptHeaderSource::Primary);
        assert_eq!(recovery.consistency, GptConsistency::BackupDamaged);
    }

    #[test]
    fn reports_conflicting_valid_headers() {
        let mut data = header_device(1, 512);
        data = make_backup_header(data, 512);
        let header_offset = 1536;
        write_u64(&mut data[header_offset..header_offset + 92], 48, 99);
        write_u32(&mut data[header_offset..header_offset + 92], 16, 0);
        let crc = crc32_ieee(&data[header_offset..header_offset + 92]);
        write_u32(&mut data[header_offset..header_offset + 92], 16, crc);

        let device = RawImage::new(data);
        let recovery = GptHeader::recover(&device, &Limits::default()).unwrap();
        assert_eq!(recovery.source, GptHeaderSource::Primary);
        assert_eq!(recovery.consistency, GptConsistency::Conflicting);
    }

    #[test]
    fn rejects_when_both_headers_are_damaged() {
        let mut data = header_device(1, 512);
        data = make_backup_header(data, 512);
        data[512..520].copy_from_slice(b"NOT GPT!");
        data[1536..1544].copy_from_slice(b"BAD GPT!");
        let device = RawImage::new(data);
        let error = GptHeader::recover(&device, &Limits::default()).unwrap_err();
        match error {
            Error::MalformedImage { reason, .. } => {
                assert!(reason.contains("both GPT headers are damaged"));
                assert!(reason.contains("primary:"));
                assert!(reason.contains("backup:"));
            }
            other => panic!("expected malformed image, got {other:?}"),
        }
    }

    #[test]
    fn rejects_entry_array_crc_mismatch() {
        let mut data = header_device(1, 512);
        write_u32(&mut data[512..604], 88, 0xDEAD_BEEF);
        write_u32(&mut data[512..604], 16, 0);
        let header_crc = crc32_ieee(&data[512..604]);
        write_u32(&mut data[512..604], 16, header_crc);
        write_u32(&mut data[512..604], 16, 0);
        let header_crc = crc32_ieee(&data[512..604]);
        write_u32(&mut data[512..604], 16, header_crc);

        let device = RawImage::new(data);
        let header = GptHeader::parse(&device, 1, &Limits::default()).unwrap();
        let error = header
            .parse_entries(&device, &Limits::default())
            .unwrap_err();
        match error {
            Error::MalformedImage { offset, .. } => assert_eq!(offset, Some(1024)),
            other => panic!("expected malformed image, got {other:?}"),
        }
    }

    #[test]
    fn rejects_entry_array_outside_device() {
        let mut data = header_device(1, 512);
        write_u64(&mut data[512..604], 72, 100);
        write_u32(&mut data[512..604], 16, 0);
        let header_crc = crc32_ieee(&data[512..604]);
        write_u32(&mut data[512..604], 16, header_crc);

        let device = RawImage::new(data);
        let header = GptHeader::parse(&device, 1, &Limits::default()).unwrap();
        let error = header
            .parse_entries(&device, &Limits::default())
            .unwrap_err();
        assert!(matches!(error, Error::MalformedImage { .. }));
    }

    #[test]
    fn rejects_truncated_entry_array() {
        let mut data = header_device(1, 512);
        write_u32(&mut data[512..604], 80, 12);
        write_u32(&mut data[512..604], 16, 0);
        let header_crc = crc32_ieee(&data[512..604]);
        write_u32(&mut data[512..604], 16, header_crc);

        let device = RawImage::new(data);
        let header = GptHeader::parse(&device, 1, &Limits::default()).unwrap();
        let error = header
            .parse_entries(&device, &Limits::default())
            .unwrap_err();
        assert!(matches!(error, Error::MalformedImage { .. }));
    }

    #[test]
    fn supports_entry_sizes_larger_than_128() {
        let mut data = header_device(1, 512);
        write_u32(&mut data[512..604], 80, 1);
        write_u32(&mut data[512..604], 84, 256);
        write_entry(
            &mut data,
            1024,
            Guid::from_bytes([1; 16]),
            Guid::from_bytes([2; 16]),
            (10, 19),
            0,
            "Large",
        );

        let partitions = parse_entries(data);
        assert_eq!(partitions.len(), 1);
        assert_eq!(partitions[0].sector_count, 10);
        assert_eq!(partitions[0].name.as_deref(), Some("Large"));
    }

    #[test]
    fn parses_entries_with_4k_blocks() {
        let mut data = header_device(1, 4096);
        write_entry(
            &mut data,
            2 * 4096,
            Guid::from_bytes([1; 16]),
            Guid::from_bytes([2; 16]),
            (10, 19),
            0,
            "FourK",
        );

        let device = RawImage::with_block_size(data, 4096).unwrap();
        let header = GptHeader::parse(&device, 1, &Limits::default()).unwrap();
        let partitions = header.parse_entries(&device, &Limits::default()).unwrap();
        assert_eq!(partitions.len(), 1);
        assert_eq!(partitions[0].name.as_deref(), Some("FourK"));
    }
}
