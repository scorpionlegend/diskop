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

use super::Guid;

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

impl GptHeader {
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

    /// Returns the size of the partition entry array in bytes.
    #[must_use]
    pub fn entry_array_bytes(&self) -> Option<u64> {
        u64::from(self.entry_count).checked_mul(u64::from(self.entry_size))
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

#[cfg(test)]
mod tests {
    use std::io;

    use super::GptHeader;
    use crate::block::BlockDevice;
    use crate::containers::RawImage;
    use crate::error::Error;
    use crate::io::ReadAt;
    use crate::limits::Limits;
    use crate::partition::Guid;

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
        write_u32(header, 16, 0xDEAD_BEEF);
        write_u64(header, 24, lba);
        write_u64(header, 32, 3);
        write_u64(header, 40, 34);
        write_u64(header, 48, 100);
        header[56..72].copy_from_slice(&[0x11; 16]);
        write_u64(header, 72, 2);
        write_u32(header, 80, 128);
        write_u32(header, 84, 128);
        write_u32(header, 88, 0xCAFE_BABE);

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
        assert_eq!(header.header_crc32, 0xDEAD_BEEF);
        assert_eq!(header.current_lba, 1);
        assert_eq!(header.alternate_lba, 3);
        assert_eq!(header.first_usable_lba, 34);
        assert_eq!(header.last_usable_lba, 100);
        assert_eq!(header.disk_guid, Guid::from_efi_bytes([0x11; 16]));
        assert_eq!(header.entry_array_lba, 2);
        assert_eq!(header.entry_count, 128);
        assert_eq!(header.entry_size, 128);
        assert_eq!(header.entry_array_crc32, 0xCAFE_BABE);
        assert_eq!(header.entry_array_bytes(), Some(16_384));
    }

    #[test]
    fn supports_4k_logical_blocks() {
        let data = header_device(1, 4096);
        let device = RawImage::with_block_size(data, 4096).unwrap();
        let header = GptHeader::parse(&device, 1, &Limits::default()).unwrap();
        assert_eq!(header.current_lba, 1);
        assert_eq!(header.entry_count, 128);
    }

    #[test]
    fn rejects_missing_signature() {
        let mut data = header_device(1, 512);
        data[512..520].copy_from_slice(b"NOT GPT!");

        let device = RawImage::new(data);
        let error = GptHeader::parse(&device, 1, &Limits::default()).unwrap_err();
        match error {
            Error::MalformedImage { offset, .. } => assert_eq!(offset, Some(512)),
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
            max_metadata_bytes: 1024,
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
}
