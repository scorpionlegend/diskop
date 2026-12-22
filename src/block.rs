//! Virtual block access over disk images and partitions.
//!
//! A block device exposes a flat sequence of fixed-size sectors or logical
//! blocks regardless of how the underlying image stores them. This module is
//! responsible for translating logical block addresses into byte ranges and
//! for enforcing bounds checks before any read reaches the byte source.
//!
//! [`BlockDevice`] is implemented by image containers such as
//! [`RawImage`](crate::containers::RawImage). Partition-backed devices and
//! cached or streaming adapters are planned.

use std::io;

use crate::io::ReadAt;

/// A random-access byte source with fixed-size block geometry.
///
/// `BlockDevice` extends [`ReadAt`] with a block size and block count, so
/// partition tables and other sector-oriented structures can be read either
/// as bytes or as whole blocks.
///
/// Implementations must return a non-zero [`block_size`](BlockDevice::block_size)
/// and a [`block_count`](BlockDevice::block_count) such that
/// `block_count * block_size` does not exceed the byte length when it is
/// known. Trailing bytes shorter than one block are not addressable as
/// blocks, but remain readable through [`ReadAt`].
pub trait BlockDevice: ReadAt {
    /// Returns the size of one block in bytes. Must be non-zero.
    fn block_size(&self) -> u32;

    /// Returns the number of whole blocks addressable through this device.
    fn block_count(&self) -> u64;

    /// Reads the block at logical block address `lba` into `buf`.
    ///
    /// `buf` must be exactly [`block_size`](BlockDevice::block_size) bytes.
    ///
    /// # Errors
    ///
    /// Returns [`io::ErrorKind::InvalidInput`] if the block size is zero, the
    /// buffer length is not exactly one block, or `lba` is out of range.
    /// Returns the underlying read error otherwise, including
    /// [`io::ErrorKind::UnexpectedEof`] for an inconsistent device whose
    /// source is shorter than its declared geometry.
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

#[cfg(test)]
mod tests {
    use std::io;

    use super::BlockDevice;
    use crate::io::ReadAt;

    struct Sectors(&'static [u8]);

    impl ReadAt for Sectors {
        fn len(&self) -> Option<u64> {
            Some(self.0.len() as u64)
        }

        fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read_at(offset, buf)
        }
    }

    impl BlockDevice for Sectors {
        fn block_size(&self) -> u32 {
            4
        }

        fn block_count(&self) -> u64 {
            2
        }
    }

    #[test]
    fn reads_a_block() {
        let device = Sectors(b"abcdefgh");
        let mut buf = [0_u8; 4];
        device.read_block(1, &mut buf).unwrap();
        assert_eq!(&buf, b"efgh");
    }

    #[test]
    fn rejects_out_of_range_block() {
        let device = Sectors(b"abcdefgh");
        let mut buf = [0_u8; 4];
        let error = device.read_block(2, &mut buf).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn rejects_wrong_buffer_size() {
        let device = Sectors(b"abcdefgh");
        let mut buf = [0_u8; 3];
        let error = device.read_block(0, &mut buf).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn block_device_is_object_safe() {
        let device: Box<dyn BlockDevice> = Box::new(Sectors(b"abcdefgh"));
        let mut buf = [0_u8; 4];
        device.read_block(0, &mut buf).unwrap();
        assert_eq!(&buf, b"abcd");
    }
}
