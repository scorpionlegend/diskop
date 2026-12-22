//! File-backed byte sources.
//!
//! [`FileSource`] wraps a read-only [`std::fs::File`] and implements
//! [`ReadAt`] with positional reads:
//!
//! - Unix: `pread` via `std::os::unix::fs::FileExt::read_at`.
//! - Windows: offset-based `NtReadFile` via
//!   `std::os::windows::fs::FileExt::seek_read`.
//!
//! Positional reads name their offset explicitly, so one source can be shared
//! across threads without a cursor. The source length is captured from file
//! metadata when it is opened; later changes to the file are not reflected in
//! [`ReadAt::len`].

use std::fs::File;
use std::io;
use std::path::Path;

use super::ReadAt;

/// A read-only, file-backed [`ReadAt`] source.
///
/// The file is opened read-only and its length is captured at construction.
/// Reads use positional I/O and never modify the file.
///
/// # Examples
///
/// ```
/// use std::io;
///
/// use diskop::io::{FileSource, ReadAt};
///
/// let path = std::env::temp_dir().join(format!("diskop-doc-{}.bin", std::process::id()));
/// std::fs::write(&path, b"hello")?;
///
/// let source = FileSource::open(&path)?;
/// let mut buf = [0_u8; 3];
/// source.read_exact_at(1, &mut buf)?;
/// assert_eq!(&buf, b"ell");
///
/// std::fs::remove_file(&path)?;
/// # Ok::<(), io::Error>(())
/// ```
#[derive(Debug)]
pub struct FileSource {
    file: File,
    len: u64,
}

impl FileSource {
    /// Opens `path` for reading and captures its current length.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be opened or its metadata cannot be
    /// read.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::from_file(File::open(path)?)
    }

    /// Creates a source from an already-open file.
    ///
    /// The caller is responsible for opening the file read-only. Its current
    /// metadata length is captured and used for [`ReadAt::len`].
    ///
    /// # Errors
    ///
    /// Returns an error if the file metadata cannot be read.
    pub fn from_file(file: File) -> io::Result<Self> {
        let len = file.metadata()?.len();
        Ok(Self { file, len })
    }
}

impl ReadAt for FileSource {
    fn len(&self) -> Option<u64> {
        Some(self.len)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let buf_len = u64::try_from(buf.len()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "buffer length does not fit in u64",
            )
        })?;
        if offset.checked_add(buf_len).is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "offset plus buffer length overflows u64",
            ));
        }
        positional_read(&self.file, offset, buf)
    }
}

#[cfg(unix)]
fn positional_read(file: &File, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
    use std::os::unix::fs::FileExt;

    file.read_at(buf, offset)
}

#[cfg(windows)]
fn positional_read(file: &File, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
    use std::os::windows::fs::FileExt;

    file.seek_read(buf, offset)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::FileSource;
    use crate::io::ReadAt;

    struct TempFile {
        path: PathBuf,
    }

    impl TempFile {
        fn new(contents: &[u8]) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "diskop-file-source-{}-{id}.bin",
                std::process::id()
            ));
            fs::write(&path, contents).unwrap();
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.path);
        }
    }

    fn source(contents: &[u8]) -> (TempFile, FileSource) {
        let temp = TempFile::new(contents);
        let source = FileSource::open(temp.path()).unwrap();
        (temp, source)
    }

    #[test]
    fn reports_captured_length() {
        let (_temp, hello) = source(b"hello");
        assert_eq!(hello.len(), Some(5));
        assert!(!hello.is_empty());

        let (_empty_temp, empty) = source(b"");
        assert_eq!(empty.len(), Some(0));
        assert!(empty.is_empty());
    }

    #[test]
    fn from_file_uses_metadata_length() {
        let temp = TempFile::new(b"abc");
        let file = fs::File::open(temp.path()).unwrap();
        let source = FileSource::from_file(file).unwrap();
        assert_eq!(source.len(), Some(3));
    }

    #[test]
    fn reads_at_offsets() {
        let (_temp, source) = source(b"hello");
        let mut buf = [0_u8; 3];
        source.read_exact_at(1, &mut buf).unwrap();
        assert_eq!(&buf, b"ell");
    }

    #[test]
    fn partial_read_crosses_eof() {
        let (_temp, source) = source(b"hello");
        let mut buf = [0_u8; 4];
        let read = source.read_at(2, &mut buf).unwrap();
        assert_eq!(read, 3);
        assert_eq!(&buf[..read], b"llo");
    }

    #[test]
    fn reads_at_and_past_eof_return_zero() {
        let (_temp, source) = source(b"hello");
        let mut buf = [0_u8; 4];
        assert_eq!(source.read_at(5, &mut buf).unwrap(), 0);
        assert_eq!(source.read_at(100, &mut buf).unwrap(), 0);
    }

    #[test]
    fn empty_buffer_reads_nothing() {
        let (_temp, source) = source(b"hello");
        assert_eq!(source.read_at(0, &mut []).unwrap(), 0);
    }

    #[test]
    fn rejects_offset_overflow() {
        let (_temp, source) = source(b"hello");
        let mut buf = [0_u8; 2];
        let error = source.read_at(u64::MAX, &mut buf).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn opening_a_missing_file_fails() {
        let temp = TempFile::new(b"");
        let path = temp.path().to_path_buf();
        drop(temp);
        assert!(FileSource::open(path).is_err());
    }

    #[test]
    fn source_is_object_safe() {
        let (_temp, source) = source(b"abc");
        let source: Box<dyn ReadAt> = Box::new(source);
        let mut buf = [0_u8; 2];
        source.read_exact_at(1, &mut buf).unwrap();
        assert_eq!(&buf, b"bc");
    }

    #[test]
    fn source_can_be_shared_across_threads() {
        let (_temp, source) = source(b"0123456789");
        let shared: Arc<dyn ReadAt> = Arc::new(source);
        let handles: Vec<_> = (0..4_u64)
            .map(|index| {
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || {
                    let mut buf = [0_u8; 2];
                    shared.read_exact_at(index * 2, &mut buf).map(|()| buf)
                })
            })
            .collect();

        let results: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap().unwrap())
            .collect();
        assert_eq!(results, [*b"01", *b"23", *b"45", *b"67"]);
    }

    #[test]
    fn reading_does_not_modify_the_file() {
        let temp = TempFile::new(b"immutable contents");
        let before = fs::read(temp.path()).unwrap();
        {
            let source = FileSource::open(temp.path()).unwrap();
            let mut buf = [0_u8; 8];
            source.read_exact_at(0, &mut buf).unwrap();
        }
        let after = fs::read(temp.path()).unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn source_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<FileSource>();
    }
}
