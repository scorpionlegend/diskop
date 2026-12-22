//! RAW/IMG image support.
//!
//! A RAW image is an unstructured byte stream: no header, no metadata, and no
//! inherent sector size. [`RawImage`] wraps any [`ReadAt`] source and exposes:
//!
//! - byte-level reads through [`ReadAt`];
//! - metadata through [`Image`] (format RAW, virtual size when known, and the
//!   configured block size as sector size);
//! - block access through [`BlockDevice`] with a caller-selected block size
//!   (512 bytes by default).
//!
//! RAW has no magic number, so detection must be a fallback rather than a
//! positive identification.

use std::io;

use crate::block::BlockDevice;
use crate::image::{Image, ImageFormat, ImageMetadata};
use crate::io::ReadAt;

/// A RAW/IMG image over a byte source.
///
/// The default block size is 512 bytes. Use
/// [`with_block_size`](RawImage::with_block_size) for optical images (2048) or
/// 4 KB disks. Trailing bytes shorter than one block remain readable through
/// [`ReadAt`] but are not addressable as blocks.
#[derive(Debug)]
pub struct RawImage<S> {
    source: S,
    block_size: u32,
    block_count: u64,
    metadata: ImageMetadata,
}

impl<S: ReadAt> RawImage<S> {
    /// The default block size, in bytes.
    pub const DEFAULT_BLOCK_SIZE: u32 = 512;

    /// Wraps `source` with the default 512-byte block size.
    pub fn new(source: S) -> Self {
        Self::from_parts(source, Self::DEFAULT_BLOCK_SIZE)
    }

    /// Wraps `source` with an explicit block size.
    ///
    /// # Errors
    ///
    /// Returns [`io::ErrorKind::InvalidInput`] if `block_size` is zero.
    pub fn with_block_size(source: S, block_size: u32) -> io::Result<Self> {
        if block_size == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "block size must be non-zero",
            ));
        }
        Ok(Self::from_parts(source, block_size))
    }

    fn from_parts(source: S, block_size: u32) -> Self {
        let len = source.len();
        let block_count = len.map_or(0, |len| len / u64::from(block_size));
        let mut metadata = ImageMetadata::new(ImageFormat::Raw).with_sector_size(block_size);
        if let Some(len) = len {
            metadata = metadata.with_virtual_size(len);
        }
        Self {
            source,
            block_size,
            block_count,
            metadata,
        }
    }
}

impl<S: ReadAt> ReadAt for RawImage<S> {
    fn len(&self) -> Option<u64> {
        self.source.len()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.source.read_at(offset, buf)
    }
}

impl<S: ReadAt> BlockDevice for RawImage<S> {
    fn block_size(&self) -> u32 {
        self.block_size
    }

    fn block_count(&self) -> u64 {
        self.block_count
    }
}

impl<S: ReadAt> Image for RawImage<S> {
    fn metadata(&self) -> &ImageMetadata {
        &self.metadata
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::RawImage;
    use crate::block::BlockDevice;
    use crate::image::{Image, ImageFormat};
    use crate::io::ReadAt;

    #[test]
    fn inspects_raw_metadata() {
        let raw = RawImage::new(&b"0123456789"[..]);
        let metadata = raw.metadata();

        assert_eq!(metadata.format(), ImageFormat::Raw);
        assert_eq!(metadata.virtual_size(), Some(10));
        assert_eq!(metadata.sector_size(), Some(512));
        assert_eq!(metadata.image_count(), None);
        assert_eq!(raw.format(), ImageFormat::Raw);
    }

    #[test]
    fn custom_block_size_is_reflected() {
        let raw = RawImage::with_block_size(&b"0123456789"[..], 4).unwrap();
        assert_eq!(raw.block_size(), 4);
        assert_eq!(raw.block_count(), 2);
        assert_eq!(raw.metadata().sector_size(), Some(4));
    }

    #[test]
    fn zero_block_size_is_rejected() {
        let error = RawImage::with_block_size(&b"x"[..], 0).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn block_access_reads_whole_blocks() {
        let raw = RawImage::with_block_size(&b"abcdefgh"[..], 4).unwrap();

        let mut buf = [0_u8; 4];
        raw.read_block(0, &mut buf).unwrap();
        assert_eq!(&buf, b"abcd");

        raw.read_block(1, &mut buf).unwrap();
        assert_eq!(&buf, b"efgh");
    }

    #[test]
    fn trailing_partial_block_is_not_addressable() {
        let raw = RawImage::with_block_size(&b"abcdefghij"[..], 4).unwrap();
        assert_eq!(raw.block_count(), 2);

        let mut buf = [0_u8; 4];
        let error = raw.read_block(2, &mut buf).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);

        let mut tail = [0_u8; 2];
        raw.read_exact_at(8, &mut tail).unwrap();
        assert_eq!(&tail, b"ij");
    }

    #[test]
    fn raw_image_delegates_byte_reads() {
        let raw = RawImage::new(&b"0123456789"[..]);
        assert_eq!(raw.len(), Some(10));

        let mut buf = [0_u8; 3];
        raw.read_exact_at(4, &mut buf).unwrap();
        assert_eq!(&buf, b"456");
    }

    struct UnknownLen(&'static [u8]);

    impl ReadAt for UnknownLen {
        fn len(&self) -> Option<u64> {
            None
        }

        fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read_at(offset, buf)
        }
    }

    #[test]
    fn unknown_length_reads_bytes_but_has_no_blocks() {
        let raw = RawImage::new(UnknownLen(b"abcdefgh"));
        assert_eq!(raw.metadata().virtual_size(), None);
        assert_eq!(raw.block_count(), 0);

        let mut buf = [0_u8; 2];
        raw.read_exact_at(0, &mut buf).unwrap();
        assert_eq!(&buf, b"ab");

        let mut block = [0_u8; 512];
        let error = raw.read_block(0, &mut block).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn raw_image_is_object_safe() {
        let raw = RawImage::new(&b"0123456789"[..]);
        let image: Box<dyn Image> = Box::new(raw);
        assert_eq!(image.format(), ImageFormat::Raw);
    }

    #[test]
    fn raw_image_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<RawImage<&'static [u8]>>();
    }
}
