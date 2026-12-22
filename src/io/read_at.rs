//! The random-access byte-source trait.
//!
//! [`ReadAt`] is the single abstraction through which Diskop reads disk
//! images. It is deliberately smaller than [`std::io::Read`] plus
//! [`std::io::Seek`]: there is no cursor, reads take `&self`, and offsets are
//! absolute `u64` byte positions.
//!
//! The design is documented on the trait itself: object safety, short-read
//! semantics, length reporting, and thread-safety bounds.

use std::io;

/// A random-access, read-only byte source.
///
/// `ReadAt` is the core abstraction of Diskop. A source may be backed by a
/// file, memory, a sub-range of another source, a virtual disk format, or a
/// test double. Reads are absolute and take `&self`, so one source can serve
/// multiple views and multiple threads at once.
///
/// # Object safety
///
/// The trait is object safe: it has no generic methods, no associated types,
/// and every method takes `&self` or is a provided method. `Box<dyn ReadAt>`,
/// `Arc<dyn ReadAt>`, and `&dyn ReadAt` are supported, which lets Diskop
/// erase internal format types at API boundaries.
///
/// # Short reads
///
/// [`read_at`](ReadAt::read_at) may return fewer bytes than requested for any
/// reason, not only at end of file. Callers must never assume a full read.
/// Use [`read_exact_at`](ReadAt::read_exact_at) when the whole buffer is
/// required; it retries short reads and interrupted operations.
///
/// # Length reporting
///
/// [`len`](ReadAt::len) returns the total length in bytes when known, or
/// `None` when it is not. `None` does not mean zero: use
/// [`is_empty`](ReadAt::is_empty) to test for a known-empty source. Parsers
/// must treat an unknown length as unknown and rely on actual reads and
/// validated bounds rather than assuming a size.
///
/// # Thread safety
///
/// `ReadAt` requires [`Send`] and [`Sync`]. Shared reads through `&self` are
/// safe by contract, so `Arc<dyn ReadAt>` can be used across threads without
/// additional bounds. Implementations that cache or otherwise mutate internal
/// state must synchronize it themselves.
///
/// # Implementor contract
///
/// - Reads are side-effect free with respect to the source: never modify it.
/// - Return `n` with `n <= buf.len()`; only `buf[..n]` is meaningful.
/// - Return `Ok(0)` when `buf` is empty or `offset` is at or past the end.
/// - Never read outside the source; validate `offset` and `buf.len()`
///   against the real length using checked arithmetic.
/// - Return an error, not a panic, if `offset` plus the buffer length
///   overflows `u64`.
/// - May return [`io::ErrorKind::Interrupted`]; other errors are terminal.
/// - Must be safe to call concurrently through shared references.
///
/// # Caller contract
///
/// - Handle short reads and retry with `read_exact_at` when needed.
/// - Validate offsets against [`len`](ReadAt::len) when a length is known.
/// - Do not assume the length is stable for a source that can change.
///
/// # Difference from `Read + Seek`
///
/// [`std::io::Read`] and [`std::io::Seek`] require `&mut self` and a shared
/// cursor, which prevents concurrent independent views. A `ReadAt` source has
/// no cursor: each call names its offset. A cursor-based adapter can be built
/// on top when needed.
///
/// # Examples
///
/// ```
/// use std::io;
///
/// use diskop::io::ReadAt;
///
/// struct Bytes(&'static [u8]);
///
/// impl ReadAt for Bytes {
///     fn len(&self) -> Option<u64> {
///         Some(self.0.len() as u64)
///     }
///
///     fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
///         let Ok(start) = usize::try_from(offset) else {
///             return Ok(0);
///         };
///         let available = self.0.get(start..).unwrap_or_default();
///         let n = available.len().min(buf.len());
///         buf[..n].copy_from_slice(&available[..n]);
///         Ok(n)
///     }
/// }
///
/// let source = Bytes(b"hello");
/// let mut buf = [0u8; 3];
/// source.read_exact_at(1, &mut buf)?;
/// assert_eq!(&buf, b"ell");
/// # Ok::<(), io::Error>(())
/// ```
pub trait ReadAt: Send + Sync {
    /// Returns the total length of the source in bytes, when known.
    ///
    /// `None` means the length is unknown, not empty. Implementations backed
    /// by a file should report its current length; dynamic sources may
    /// observe changes between calls.
    #[must_use]
    fn len(&self) -> Option<u64>;

    /// Reads up to `buf.len()` bytes starting at `offset`.
    ///
    /// Returns the number of bytes written to `buf`. A return of `0` means
    /// `buf` was empty or `offset` is at or past the end of the source.
    ///
    /// The caller must not assume that a non-zero result fills the buffer.
    /// Only `buf[..n]` is meaningful after a successful call.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying source fails, or if `offset` plus
    /// the buffer length cannot be represented as a `u64`. Implementations
    /// may return [`io::ErrorKind::Interrupted`]; use
    /// [`read_exact_at`](ReadAt::read_exact_at) to retry automatically.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize>;

    /// Returns `true` if the source is known to be empty.
    ///
    /// Sources with an unknown length return `false`.
    #[must_use]
    fn is_empty(&self) -> bool {
        self.len() == Some(0)
    }

    /// Reads exactly `buf.len()` bytes at `offset`, filling `buf`.
    ///
    /// Short reads and [`io::ErrorKind::Interrupted`] are retried until the
    /// buffer is full.
    ///
    /// # Errors
    ///
    /// - [`io::ErrorKind::UnexpectedEof`] if the source ends before `buf` is
    ///   filled.
    /// - [`io::ErrorKind::InvalidInput`] if the offset would overflow `u64`.
    /// - [`io::ErrorKind::InvalidData`] if an implementation reports more
    ///   bytes than were requested.
    /// - Any terminal error from [`read_at`](ReadAt::read_at).
    fn read_exact_at(&self, mut offset: u64, mut buf: &mut [u8]) -> io::Result<()> {
        while !buf.is_empty() {
            match self.read_at(offset, buf) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "failed to fill whole buffer",
                    ));
                }
                Ok(n) => {
                    let rest = buf.get_mut(n..).ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            "ReadAt implementation returned more bytes than requested",
                        )
                    })?;
                    let n = u64::try_from(n).map_err(|_| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            "read length does not fit in u64",
                        )
                    })?;
                    offset = offset.checked_add(n).ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidInput, "offset overflow")
                    })?;
                    buf = rest;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

/// Validates that `offset` plus `len` bytes is representable as a `u64`.
pub(crate) fn check_range(offset: u64, len: usize) -> io::Result<()> {
    let len = u64::try_from(len).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "buffer length does not fit in u64",
        )
    })?;
    offset.checked_add(len).map(|_| ()).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "offset plus buffer length overflows u64",
        )
    })
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::ReadAt;

    struct Bytes {
        data: &'static [u8],
        max_chunk: usize,
    }

    impl Bytes {
        fn new(data: &'static [u8]) -> Self {
            Self {
                data,
                max_chunk: usize::MAX,
            }
        }

        fn short(data: &'static [u8], max_chunk: usize) -> Self {
            Self { data, max_chunk }
        }
    }

    impl ReadAt for Bytes {
        fn len(&self) -> Option<u64> {
            Some(self.data.len() as u64)
        }

        fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            let Ok(start) = usize::try_from(offset) else {
                return Ok(0);
            };
            let Some(available) = self.data.get(start..) else {
                return Ok(0);
            };
            let n = available.len().min(buf.len()).min(self.max_chunk);
            buf[..n].copy_from_slice(&available[..n]);
            Ok(n)
        }
    }

    struct UnknownLen;

    impl ReadAt for UnknownLen {
        fn len(&self) -> Option<u64> {
            None
        }

        fn read_at(&self, _offset: u64, _buf: &mut [u8]) -> io::Result<usize> {
            Ok(0)
        }
    }

    struct InterruptedOnce {
        attempts: AtomicUsize,
        inner: Bytes,
    }

    impl ReadAt for InterruptedOnce {
        fn len(&self) -> Option<u64> {
            self.inner.len()
        }

        fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            if self.attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            self.inner.read_at(offset, buf)
        }
    }

    struct MaxLen;

    impl ReadAt for MaxLen {
        fn len(&self) -> Option<u64> {
            Some(u64::MAX)
        }

        fn read_at(&self, _offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            buf.fill(0);
            Ok(buf.len())
        }
    }

    struct Overlong;

    impl ReadAt for Overlong {
        fn len(&self) -> Option<u64> {
            Some(1)
        }

        fn read_at(&self, _offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            Ok(buf.len() + 1)
        }
    }

    struct NoRead;

    impl ReadAt for NoRead {
        fn len(&self) -> Option<u64> {
            Some(0)
        }

        fn read_at(&self, _offset: u64, _buf: &mut [u8]) -> io::Result<usize> {
            panic!("read_at must not be called for an empty buffer")
        }
    }

    #[test]
    fn exact_reads_fill_across_short_reads() {
        let source = Bytes::short(b"abcdef", 2);
        let mut buf = [0_u8; 4];
        source.read_exact_at(1, &mut buf).unwrap();
        assert_eq!(&buf, b"bcde");
    }

    #[test]
    fn exact_reads_report_unexpected_eof() {
        let source = Bytes::new(b"abc");
        let mut buf = [0_u8; 4];
        let error = source.read_exact_at(2, &mut buf).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn exact_reads_of_empty_buffers_do_not_touch_the_source() {
        let mut empty: [u8; 0] = [];
        NoRead.read_exact_at(0, &mut empty).unwrap();
    }

    #[test]
    fn reads_past_the_end_return_zero() {
        let source = Bytes::new(b"abc");
        let mut buf = [0_u8; 4];
        assert_eq!(source.read_at(10, &mut buf).unwrap(), 0);
    }

    #[test]
    fn is_empty_uses_known_length() {
        assert!(Bytes::new(b"").is_empty());
        assert!(!Bytes::new(b"a").is_empty());
        assert!(!UnknownLen.is_empty());
    }

    #[test]
    fn read_at_is_object_safe() {
        let source: Box<dyn ReadAt> = Box::new(Bytes::new(b"abc"));
        let mut buf = [0_u8; 2];
        source.read_exact_at(1, &mut buf).unwrap();
        assert_eq!(&buf, b"bc");
    }

    #[test]
    fn sources_can_be_shared_across_threads() {
        let source: Arc<dyn ReadAt> = Arc::new(Bytes::new(b"abcdef"));

        let first = {
            let source = Arc::clone(&source);
            std::thread::spawn(move || {
                let mut buf = [0_u8; 2];
                source.read_exact_at(0, &mut buf).map(|()| buf)
            })
        };
        let second = {
            let source = Arc::clone(&source);
            std::thread::spawn(move || {
                let mut buf = [0_u8; 2];
                source.read_exact_at(4, &mut buf).map(|()| buf)
            })
        };

        assert_eq!(first.join().unwrap().unwrap(), *b"ab");
        assert_eq!(second.join().unwrap().unwrap(), *b"ef");
    }

    #[test]
    fn exact_reads_retry_interrupted() {
        let source = InterruptedOnce {
            attempts: AtomicUsize::new(0),
            inner: Bytes::new(b"abc"),
        };
        let mut buf = [0_u8; 3];
        source.read_exact_at(0, &mut buf).unwrap();
        assert_eq!(&buf, b"abc");
        assert_eq!(source.attempts.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn exact_reads_reject_offset_overflow() {
        let mut buf = [0_u8; 2];
        let error = MaxLen.read_exact_at(u64::MAX, &mut buf).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn exact_reads_reject_overlong_implementation_reads() {
        let mut buf = [0_u8; 2];
        let error = Overlong.read_exact_at(0, &mut buf).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }
}
