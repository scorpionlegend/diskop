//! Adapters over [`ReadAt`] sources.
//!
//! [`SubRange`] restricts a source to a fixed byte range. It validates the
//! range against the source length when known, clamps every read to the
//! range, and never exposes bytes outside it. A "limited" view is simply a
//! sub-range starting at zero.
//!
//! The [`ReadAt::read_exact_at`] helper is part of the trait; adapters inherit
//! it and retry short reads without ever leaving their own bounds.

use std::io;

use super::ReadAt;

/// A [`ReadAt`] view limited to a byte range of another source.
///
/// Reads are translated to absolute offsets in the underlying source and
/// clamped to the range, so they can never escape it even if the source has
/// more data. The range end is validated against the source length when the
/// length is known.
///
/// # Examples
///
/// ```
/// use std::io;
///
/// use diskop::io::{ReadAt, SubRange};
///
/// let source: &[u8] = b"0123456789";
/// let window = SubRange::new(source, 2, 5)?;
///
/// let mut buf = [0_u8; 4];
/// window.read_exact_at(1, &mut buf)?;
/// assert_eq!(&buf, b"3456");
/// # Ok::<(), io::Error>(())
/// ```
#[derive(Debug)]
pub struct SubRange<S> {
    source: S,
    start: u64,
    len: u64,
}

impl<S: ReadAt> SubRange<S> {
    /// Creates a view of `len` bytes starting at `start` in `source`.
    ///
    /// # Errors
    ///
    /// Returns [`io::ErrorKind::InvalidInput`] if `start + len` overflows
    /// `u64`, or if the end of the range is beyond a known source length.
    /// Sources with an unknown length are accepted; reads then stop at the
    /// source's real end.
    pub fn new(source: S, start: u64, len: u64) -> io::Result<Self> {
        let end = start
            .checked_add(len)
            .ok_or_else(|| invalid_input("sub-range end overflows u64"))?;
        if source.len().is_some_and(|total| end > total) {
            return Err(invalid_input("sub-range end exceeds source length"));
        }
        Ok(Self { source, start, len })
    }
}

impl<S: ReadAt> ReadAt for SubRange<S> {
    fn len(&self) -> Option<u64> {
        Some(self.len)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || offset >= self.len {
            return Ok(0);
        }

        let remaining = self.len - offset;
        let max = usize::try_from(remaining).unwrap_or(usize::MAX);
        let n = buf.len().min(max);
        let start = self
            .start
            .checked_add(offset)
            .ok_or_else(|| invalid_input("sub-range offset overflows u64"))?;
        self.source.read_at(start, &mut buf[..n])
    }
}

fn invalid_input(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::SubRange;
    use crate::io::ReadAt;

    struct UnknownLen(&'static [u8]);

    impl ReadAt for UnknownLen {
        fn len(&self) -> Option<u64> {
            None
        }

        fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read_at(offset, buf)
        }
    }

    struct Short {
        data: &'static [u8],
        max: usize,
    }

    impl ReadAt for Short {
        fn len(&self) -> Option<u64> {
            Some(self.data.len() as u64)
        }

        fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            let n = buf.len().min(self.max);
            self.data.read_at(offset, &mut buf[..n])
        }
    }

    #[test]
    fn clamps_reads_to_the_range() {
        let source: &[u8] = b"0123456789";
        let window = SubRange::new(source, 2, 5).unwrap();
        assert_eq!(window.len(), Some(5));

        let mut buf = [0_u8; 4];
        window.read_exact_at(0, &mut buf).unwrap();
        assert_eq!(&buf, b"2345");

        let mut buf = [0_u8; 4];
        let read = window.read_at(3, &mut buf).unwrap();
        assert_eq!(read, 2);
        assert_eq!(&buf[..read], b"56");
    }

    #[test]
    fn reads_at_or_past_end_return_zero() {
        let source: &[u8] = b"0123456789";
        let window = SubRange::new(source, 2, 5).unwrap();
        let mut buf = [0_u8; 4];
        assert_eq!(window.read_at(5, &mut buf).unwrap(), 0);
        assert_eq!(window.read_at(100, &mut buf).unwrap(), 0);
    }

    #[test]
    fn empty_ranges_and_buffers() {
        let source: &[u8] = b"0123456789";
        let empty = SubRange::new(source, 3, 0).unwrap();
        assert_eq!(empty.len(), Some(0));
        assert!(empty.is_empty());

        let mut buf = [0_u8; 4];
        assert_eq!(empty.read_at(0, &mut buf).unwrap(), 0);

        let window = SubRange::new(source, 0, 4).unwrap();
        let mut empty_buf: [u8; 0] = [];
        assert_eq!(window.read_at(0, &mut empty_buf).unwrap(), 0);
    }

    #[test]
    fn rejects_ranges_beyond_known_length() {
        let source: &[u8] = b"0123456789";

        let error = SubRange::new(source, 8, 3).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);

        let error = SubRange::new(source, u64::MAX, 2).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn accepts_ranges_for_unknown_length_sources() {
        let window = SubRange::new(UnknownLen(b"abc"), 1, 5).unwrap();
        assert_eq!(window.len(), Some(5));

        let mut buf = [0_u8; 5];
        let read = window.read_at(0, &mut buf).unwrap();
        assert_eq!(read, 2);
        assert_eq!(&buf[..read], b"bc");

        let error = window.read_exact_at(0, &mut buf).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn exact_reads_retry_short_reads() {
        let source = Short {
            data: b"abcdef",
            max: 2,
        };
        let window = SubRange::new(source, 1, 4).unwrap();
        let mut buf = [0_u8; 4];
        window.read_exact_at(0, &mut buf).unwrap();
        assert_eq!(&buf, b"bcde");
    }

    #[test]
    fn nested_ranges_compose() {
        let source: &[u8] = b"0123456789";
        let outer = SubRange::new(source, 2, 6).unwrap();
        let inner = SubRange::new(outer, 1, 3).unwrap();

        let mut buf = [0_u8; 3];
        inner.read_exact_at(0, &mut buf).unwrap();
        assert_eq!(&buf, b"345");
    }

    #[test]
    fn adapter_is_object_safe() {
        let source: &[u8] = b"0123456789";
        let window = SubRange::new(source, 2, 5).unwrap();
        let boxed: Box<dyn ReadAt> = Box::new(window);

        let mut buf = [0_u8; 2];
        boxed.read_exact_at(0, &mut buf).unwrap();
        assert_eq!(&buf, b"23");
    }

    #[test]
    fn adapter_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<SubRange<&'static [u8]>>();
    }
}
