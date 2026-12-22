//! Memory-backed byte sources.
//!
//! [`ReadAt`] is implemented for borrowed byte slices ([`&[u8]`]), owned
//! buffers ([`Vec<u8>`]), and shared immutable buffers ([`Arc<[u8]>`],
//! [`Arc<Vec<u8>>`]). Reads are simple bounds-checked copies and never modify
//! the buffer.
//!
//! Because slices and vectors already have inherent `len` and `is_empty`
//! methods, call the trait methods explicitly when the return type matters:
//! `ReadAt::len(&value)`. Inside generic code with a `ReadAt` bound, normal
//! method syntax resolves to the trait.
//!
//! # Examples
//!
//! ```
//! use std::io;
//!
//! use diskop::io::ReadAt;
//!
//! let data: &[u8] = b"hello";
//! let mut buf = [0_u8; 3];
//! data.read_exact_at(1, &mut buf)?;
//! assert_eq!(&buf, b"ell");
//! # Ok::<(), io::Error>(())
//! ```

use std::io;
use std::sync::Arc;

use super::ReadAt;
use super::read_at::check_range;

fn slice_len(data: &[u8]) -> Option<u64> {
    u64::try_from(data.len()).ok()
}

fn read_slice(data: &[u8], offset: u64, buf: &mut [u8]) -> io::Result<usize> {
    if buf.is_empty() {
        return Ok(0);
    }
    check_range(offset, buf.len())?;
    let Ok(start) = usize::try_from(offset) else {
        return Ok(0);
    };
    let Some(available) = data.get(start..) else {
        return Ok(0);
    };
    let n = available.len().min(buf.len());
    buf[..n].copy_from_slice(&available[..n]);
    Ok(n)
}

impl ReadAt for &[u8] {
    fn len(&self) -> Option<u64> {
        slice_len(self)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        read_slice(self, offset, buf)
    }
}

impl ReadAt for Vec<u8> {
    fn len(&self) -> Option<u64> {
        slice_len(self)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        read_slice(self, offset, buf)
    }
}

impl ReadAt for Arc<[u8]> {
    fn len(&self) -> Option<u64> {
        slice_len(self)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        read_slice(self, offset, buf)
    }
}

impl ReadAt for Arc<Vec<u8>> {
    fn len(&self) -> Option<u64> {
        slice_len(self)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        read_slice(self, offset, buf)
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::Arc;

    use super::ReadAt;

    fn exercise(source: &impl ReadAt, data: &[u8]) {
        assert_eq!(source.len(), Some(u64::try_from(data.len()).unwrap()));
        assert!(!source.is_empty());

        let mut buf = [0_u8; 5];
        source.read_exact_at(0, &mut buf).unwrap();
        assert_eq!(&buf, &data[..5]);

        let mut buf = [0_u8; 5];
        source.read_exact_at(6, &mut buf).unwrap();
        assert_eq!(&buf, &data[6..11]);

        let mut buf = [0_u8; 8];
        let read = source.read_at(8, &mut buf).unwrap();
        assert_eq!(read, 3);
        assert_eq!(&buf[..read], &data[8..]);

        let mut buf = [0_u8; 4];
        assert_eq!(source.read_at(11, &mut buf).unwrap(), 0);
        assert_eq!(source.read_at(1_000, &mut buf).unwrap(), 0);
        assert_eq!(source.read_at(1 << 40, &mut buf).unwrap(), 0);

        let mut empty: [u8; 0] = [];
        assert_eq!(source.read_at(0, &mut empty).unwrap(), 0);

        let error = source.read_at(u64::MAX, &mut buf).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);

        let error = source.read_exact_at(9, &mut buf).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn borrowed_slices_implement_read_at() {
        let source: &[u8] = b"hello world";
        exercise(&source, b"hello world");
    }

    #[test]
    fn vec_buffers_implement_read_at() {
        exercise(&b"hello world".to_vec(), b"hello world");
    }

    #[test]
    fn shared_slices_implement_read_at() {
        let data: Arc<[u8]> = Arc::from(b"hello world".to_vec());
        exercise(&data, b"hello world");
    }

    #[test]
    fn shared_vecs_implement_read_at() {
        let data: Arc<Vec<u8>> = Arc::new(b"hello world".to_vec());
        exercise(&data, b"hello world");
    }

    #[test]
    fn empty_sources_report_zero_length() {
        let empty: &[u8] = &[];
        assert_eq!(ReadAt::len(&empty), Some(0));
        assert!(ReadAt::is_empty(&empty));
    }

    #[test]
    fn memory_sources_are_object_safe() {
        let source: Box<dyn ReadAt> = Box::new(vec![1_u8, 2, 3]);
        let mut buf = [0_u8; 2];
        source.read_exact_at(1, &mut buf).unwrap();
        assert_eq!(buf, [2, 3]);
    }

    #[test]
    fn shared_buffers_can_be_read_across_threads() {
        let data: Arc<[u8]> = Arc::from(b"0123456789".to_vec());
        let handle = {
            let data = Arc::clone(&data);
            std::thread::spawn(move || {
                let mut buf = [0_u8; 2];
                data.read_exact_at(4, &mut buf).map(|()| buf)
            })
        };
        assert_eq!(handle.join().unwrap().unwrap(), *b"45");
    }
}
