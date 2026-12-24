//! Virtual block access over disk images and partitions.
//!
//! A block device exposes a flat sequence of fixed-size sectors or logical
//! blocks regardless of how the underlying image stores them.
//! `PartitionBlockDevice` constrains a source to one partition's byte extent.

use std::io;

use crate::io::ReadAt;
use crate::partition::Partition;

/// A random-access source with fixed-size block geometry.
pub trait BlockDevice: ReadAt {
    /// Returns the size of one block in bytes.
    fn block_size(&self) -> u32;

    /// Returns the number of addressable whole blocks.
    fn block_count(&self) -> u64;

    /// Reads one block at logical block address `lba`.
    fn read_block(&self, lba: u64, buf: &mut [u8]) -> io::Result<()> {
        let block_size = self.block_size();
        if block_size == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "block size must be non-zero",
            ));
        }
        let expected = usize::try_from(block_size).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "block size does not fit in usize",
            )
        })?;
        if buf.len() != expected {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "buffer length must equal the block size",
            ));
        }
        if lba >= self.block_count() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "logical block address is out of range",
            ));
        }
        let offset = lba.checked_mul(u64::from(block_size)).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "block offset overflows u64")
        })?;
        self.read_exact_at(offset, buf)
    }
}

/// A block device constrained to one partition's byte range.
///
/// The sector size is explicit because MBR and GPT partitions are measured in
/// logical sectors and the underlying image may use 512-byte or 4096-byte
/// sectors.
#[derive(Debug, Clone)]
pub struct PartitionBlockDevice<S> {
    source: S,
    byte_range: std::ops::Range<u64>,
    sector_size: u32,
    block_count: u64,
}

impl<S: ReadAt> PartitionBlockDevice<S> {
    /// Creates a partition-backed block device.
    ///
    /// # Errors
    ///
    /// Returns `InvalidInput` if the sector size is zero or the partition range
    /// cannot be represented by the source. The partition is not allowed to
    /// extend past a known source length.
    pub fn new(source: S, partition: &Partition, sector_size: u32) -> io::Result<Self> {
        if sector_size == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sector size must be non-zero",
            ));
        }
        let byte_range = partition.byte_range(sector_size).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "partition byte range overflows u64",
            )
        })?;

        if let Some(source_len) = source.len() {
            if byte_range.end > source_len {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "partition range exceeds source length",
                ));
            }
        }

        let block_count = partition.sector_count;
        Ok(Self {
            source,
            byte_range,
            sector_size,
            block_count,
        })
    }

    /// Returns the partition's absolute byte range.
    #[must_use]
    pub fn byte_range(&self) -> std::ops::Range<u64> {
        self.byte_range.clone()
    }
}

impl<S: ReadAt> ReadAt for PartitionBlockDevice<S> {
    fn len(&self) -> Option<u64> {
        self.byte_range.end.checked_sub(self.byte_range.start)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let range_len = self
            .byte_range
            .end
            .checked_sub(self.byte_range.start)
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "partition range is invalid")
            })?;
        if buf.is_empty() || offset >= range_len {
            return Ok(0);
        }

        let remaining = range_len - offset;
        let requested = u64::try_from(buf.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "buffer length does not fit in u64",
            )
        })?;
        let read_len = requested.min(remaining);
        let usize_len = usize::try_from(read_len).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "partition read length does not fit in usize",
            )
        })?;

        let source_offset = self.byte_range.start.checked_add(offset).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "partition source offset overflows u64",
            )
        })?;
        self.source.read_at(source_offset, &mut buf[..usize_len])
    }
}

impl<S: ReadAt> BlockDevice for PartitionBlockDevice<S> {
    fn block_size(&self) -> u32 {
        self.sector_size
    }

    fn block_count(&self) -> u64 {
        self.block_count
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::PartitionBlockDevice;
    use crate::block::BlockDevice;
    use crate::io::ReadAt;
    use crate::partition::{Partition, PartitionScheme, PartitionType};

    fn partition(start_lba: u64, sector_count: u64) -> Partition {
        Partition {
            scheme: PartitionScheme::Gpt,
            index: 1,
            start_lba,
            sector_count,
            type_id: PartitionType::Mbr(0x83),
            name: None,
            unique_id: None,
            attributes: 0,
            flags: 0,
        }
    }

    #[test]
    fn reads_only_within_partition() {
        let data = vec![0_u8; 4096];
        let partition = partition(2, 4);
        let device = PartitionBlockDevice::new(data.as_slice(), &partition, 512).unwrap();

        assert_eq!(device.len(), Some(2048));
        assert_eq!(device.block_size(), 512);
        assert_eq!(device.block_count(), 4);

        let mut buf = [0_u8; 512];
        let read = device.read_at(0, &mut buf).unwrap();
        assert_eq!(read, 512);
    }

    #[test]
    fn block_reads_translate_lbas() {
        let data = vec![0_u8; 4096];
        let partition = partition(1, 2);
        let device = PartitionBlockDevice::new(data.as_slice(), &partition, 512).unwrap();

        let mut buf = [0_u8; 512];
        device.read_block(0, &mut buf).unwrap();
        device.read_block(1, &mut buf).unwrap();

        let error = device.read_block(2, &mut buf).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn rejects_sector_size_zero() {
        let data = b"abcdefgh";
        let partition = partition(0, 1);
        let error = PartitionBlockDevice::new(data.as_slice(), &partition, 0).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn rejects_partition_past_source_length() {
        let data = b"abc";
        let partition = partition(1, 1);
        let error = PartitionBlockDevice::new(data.as_slice(), &partition, 512).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn supports_4k_sectors() {
        let data = vec![0_u8; 16 * 4096];
        let partition = partition(2, 3);
        let device = PartitionBlockDevice::new(data.as_slice(), &partition, 4096).unwrap();

        assert_eq!(device.block_size(), 4096);
        assert_eq!(device.block_count(), 3);
        assert_eq!(device.len(), Some(12_288));
    }

    #[test]
    fn byte_reads_are_clamped_to_partition_end() {
        let data = vec![0xA5_u8; 4096];
        let partition = partition(1, 1);
        let device = PartitionBlockDevice::new(data.as_slice(), &partition, 512).unwrap();

        let mut buf = [0_u8; 1024];
        let read = device.read_at(0, &mut buf).unwrap();
        assert_eq!(read, 512);
        assert!(buf[..read].iter().all(|byte| *byte == 0xA5));
    }

    #[test]
    fn partition_device_is_object_safe_and_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<PartitionBlockDevice<&'static [u8]>>();

        let data = vec![0_u8; 512];
        let partition = partition(0, 1);
        let device: Box<dyn BlockDevice> =
            Box::new(PartitionBlockDevice::new(data.as_slice(), &partition, 512).unwrap());

        let mut buf = [0_u8; 512];
        let read = device.read_at(0, &mut buf).unwrap();
        assert_eq!(read, 512);
    }
}
