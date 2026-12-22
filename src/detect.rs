//! Disk-image format identification.
//!
//! Detection is evidence-based, not a guess. [`SignatureRegistry`] holds
//! fixed-offset [`Signature`] probes and returns a [`Detection`]:
//!
//! - [`Detection::Unique`] when exactly one format matched;
//! - [`Detection::Ambiguous`] when several matched (for example a hybrid
//!   ISO/UDF image);
//! - [`Detection::Unknown`] when none matched.
//!
//! Detection never falls back to RAW on its own: RAW has no signature, so the
//! caller must choose it explicitly.
//!
//! A matching signature is evidence, not proof. Opening a container performs
//! structural validation; detection only narrows the candidates without
//! inventing certainty.
//!
//! Built-in signatures cover the documented magics of WIM, VHD, VHDX, QCOW2,
//! ISO 9660, and UDF. ESD shares the WIM magic and is classified from WIM
//! metadata later, not by a separate signature. UDF is probed through the
//! volume recognition sequence's NSR descriptors.

use crate::error::{Error, Result};
use crate::image::ImageFormat;
use crate::io::ReadAt;

/// Where a signature is located in a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Offset {
    /// Absolute byte offset from the start of the source.
    Start(u64),
    /// Byte offset of the signature start, measured back from the end.
    ///
    /// Requires a source that reports its length.
    FromEnd(u64),
}

/// One fixed-offset magic-number probe.
///
/// Offsets are either absolute from the start or relative to the end of the
/// source. An empty magic never matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Signature {
    format: ImageFormat,
    offset: Offset,
    magic: &'static [u8],
}

impl Signature {
    /// Creates a signature at an absolute offset from the start.
    #[must_use]
    pub const fn at_start(format: ImageFormat, offset: u64, magic: &'static [u8]) -> Self {
        Self {
            format,
            offset: Offset::Start(offset),
            magic,
        }
    }

    /// Creates a signature at an offset measured back from the end.
    ///
    /// For example, a 512-byte footer at the end of a file starts at
    /// `from_end = 512`.
    #[must_use]
    pub const fn from_end(format: ImageFormat, from_end: u64, magic: &'static [u8]) -> Self {
        Self {
            format,
            offset: Offset::FromEnd(from_end),
            magic,
        }
    }

    fn matches<S: ReadAt + ?Sized>(&self, source: &S) -> Result<bool> {
        if self.magic.is_empty() {
            return Ok(false);
        }

        let offset = match self.offset {
            Offset::Start(offset) => offset,
            Offset::FromEnd(from_end) => {
                let Some(len) = source.len() else {
                    return Ok(false);
                };
                let Some(offset) = len.checked_sub(from_end) else {
                    return Ok(false);
                };
                offset
            }
        };

        let magic_len = u64::try_from(self.magic.len())
            .map_err(|_| Error::invalid_argument("signature length does not fit in u64"))?;
        let Some(end) = offset.checked_add(magic_len) else {
            return Ok(false);
        };
        if source.len().is_some_and(|len| end > len) {
            return Ok(false);
        }

        let mut buf = vec![0_u8; self.magic.len()];
        match source.read_exact_at(offset, &mut buf) {
            Ok(()) => Ok(buf.as_slice() == self.magic),
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
            Err(error) => Err(Error::io_at("probing image signature", offset, error)),
        }
    }
}

/// The outcome of probing a source.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Detection {
    /// Exactly one format matched.
    Unique(ImageFormat),
    /// Two or more formats matched; the caller must choose.
    ///
    /// Candidates are in registration order and are unique.
    Ambiguous(Vec<ImageFormat>),
    /// No signature matched.
    Unknown,
}

impl Detection {
    /// Returns the format when the result is unique.
    #[must_use]
    pub const fn unique(&self) -> Option<ImageFormat> {
        match self {
            Self::Unique(format) => Some(*format),
            _ => None,
        }
    }

    /// Returns `true` when more than one format matched.
    #[must_use]
    pub const fn is_ambiguous(&self) -> bool {
        matches!(self, Self::Ambiguous(_))
    }

    /// Returns `true` when no format matched.
    #[must_use]
    pub const fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown)
    }
}

/// An ordered collection of signature probes.
///
/// Use [`builtin`](SignatureRegistry::builtin) for the standard registry or
/// [`empty`](SignatureRegistry::empty) to build a custom one. Candidate order
/// follows registration order, and duplicate signatures for one format are
/// collapsed into a single candidate.
#[derive(Debug, Clone)]
pub struct SignatureRegistry {
    signatures: Vec<Signature>,
}

impl SignatureRegistry {
    /// Creates an empty registry.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            signatures: Vec::new(),
        }
    }

    /// Creates a registry with signatures for the supported formats.
    ///
    /// UDF is probed at the NSR descriptor of the volume recognition sequence.
    /// The sequence can be preceded by ISO 9660 descriptors on hybrid images,
    /// so the first several 2048-byte slots are checked.
    #[must_use]
    pub fn builtin() -> Self {
        let mut registry = Self::empty();

        registry.register(Signature::at_start(ImageFormat::Wim, 0, b"MSWIM\0\0\0"));
        registry.register(Signature::at_start(ImageFormat::Vhd, 0, b"conectix"));
        registry.register(Signature::from_end(ImageFormat::Vhd, 512, b"conectix"));
        registry.register(Signature::at_start(ImageFormat::Vhdx, 0, b"vhdxfile"));
        registry.register(Signature::at_start(ImageFormat::Qcow2, 0, b"QFI\xfb"));

        registry.register(Signature::at_start(ImageFormat::Iso9660, 0x8001, b"CD001"));
        for slot in 1..=7_u64 {
            let offset = 0x8000 + slot * 2048 + 1;
            registry.register(Signature::at_start(ImageFormat::Udf, offset, b"NSR02"));
            registry.register(Signature::at_start(ImageFormat::Udf, offset, b"NSR03"));
        }

        registry
    }

    /// Adds a signature probe.
    pub fn register(&mut self, signature: Signature) {
        self.signatures.push(signature);
    }

    /// Probes `source` and returns the matching formats.
    ///
    /// Signatures whose offsets are outside the source are treated as
    /// non-matches. A real I/O failure is returned as an error with context.
    pub fn probe<S: ReadAt + ?Sized>(&self, source: &S) -> Result<Detection> {
        let mut candidates = Vec::new();
        for signature in &self.signatures {
            if signature.matches(source)? && !candidates.contains(&signature.format) {
                candidates.push(signature.format);
            }
        }

        if candidates.len() > 1 {
            Ok(Detection::Ambiguous(candidates))
        } else {
            Ok(candidates
                .pop()
                .map_or(Detection::Unknown, Detection::Unique))
        }
    }
}

/// Detects the format of `source` using the built-in signatures.
pub fn detect<S: ReadAt + ?Sized>(source: &S) -> Result<Detection> {
    SignatureRegistry::builtin().probe(source)
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::{Detection, Signature, SignatureRegistry, detect};
    use crate::error::Error;
    use crate::image::ImageFormat;
    use crate::io::ReadAt;

    fn with_magic(offset: usize, magic: &[u8]) -> Vec<u8> {
        let mut data = vec![0_u8; offset + magic.len()];
        data[offset..offset + magic.len()].copy_from_slice(magic);
        data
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

    struct Failing;

    impl ReadAt for Failing {
        fn len(&self) -> Option<u64> {
            Some(64)
        }

        fn read_at(&self, _offset: u64, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "denied"))
        }
    }

    #[test]
    fn builtin_detects_wim() {
        let data = with_magic(0, b"MSWIM\0\0\0");
        assert_eq!(detect(&data).unwrap(), Detection::Unique(ImageFormat::Wim));
    }

    #[test]
    fn builtin_detects_vhdx_and_qcow2() {
        assert_eq!(
            detect(&with_magic(0, b"vhdxfile")).unwrap(),
            Detection::Unique(ImageFormat::Vhdx)
        );
        assert_eq!(
            detect(&with_magic(0, b"QFI\xfb")).unwrap(),
            Detection::Unique(ImageFormat::Qcow2)
        );
    }

    #[test]
    fn builtin_detects_vhd_from_end_footer() {
        let mut data = vec![0_u8; 1024];
        data[512..520].copy_from_slice(b"conectix");
        assert_eq!(detect(&data).unwrap(), Detection::Unique(ImageFormat::Vhd));
    }

    #[test]
    fn builtin_detects_iso() {
        let data = with_magic(0x8001, b"CD001");
        assert_eq!(
            detect(&data).unwrap(),
            Detection::Unique(ImageFormat::Iso9660)
        );
    }

    #[test]
    fn builtin_detects_udf() {
        let data = with_magic(0x8801, b"NSR02");
        assert_eq!(detect(&data).unwrap(), Detection::Unique(ImageFormat::Udf));
    }

    #[test]
    fn hybrid_iso_udf_is_explicitly_ambiguous() {
        let mut data = vec![0_u8; 0x9001 + 5];
        data[0x8001..0x8006].copy_from_slice(b"CD001");
        data[0x8801..0x8806].copy_from_slice(b"NSR03");

        let detection = detect(&data).unwrap();
        let Detection::Ambiguous(candidates) = detection else {
            panic!("expected ambiguity, got a different result");
        };
        assert_eq!(candidates.len(), 2);
        assert!(candidates.contains(&ImageFormat::Iso9660));
        assert!(candidates.contains(&ImageFormat::Udf));
    }

    #[test]
    fn custom_registry_can_be_ambiguous() {
        let mut registry = SignatureRegistry::empty();
        registry.register(Signature::at_start(ImageFormat::Wim, 0, b"TEST"));
        registry.register(Signature::at_start(ImageFormat::Vhd, 0, b"TEST"));

        let source: &[u8] = b"TEST";
        let detection = registry.probe(&source).unwrap();
        assert!(detection.is_ambiguous());
        assert_eq!(detection.unique(), None);
    }

    #[test]
    fn duplicate_signatures_for_one_format_collapse() {
        let mut registry = SignatureRegistry::empty();
        registry.register(Signature::at_start(ImageFormat::Raw, 0, b"AB"));
        registry.register(Signature::at_start(ImageFormat::Raw, 0, b"AB"));

        let source: &[u8] = b"AB";
        assert_eq!(
            registry.probe(&source).unwrap(),
            Detection::Unique(ImageFormat::Raw)
        );
    }

    #[test]
    fn nothing_matching_is_unknown() {
        let data = vec![0_u8; 64];
        assert!(detect(&data).unwrap().is_unknown());
        assert!(
            SignatureRegistry::empty()
                .probe(&data)
                .unwrap()
                .is_unknown()
        );
    }

    #[test]
    fn from_end_requires_a_known_length() {
        let mut registry = SignatureRegistry::empty();
        registry.register(Signature::from_end(ImageFormat::Vhd, 512, b"conectix"));

        let source = UnknownLen(&[0_u8; 1024]);
        assert!(registry.probe(&source).unwrap().is_unknown());
    }

    #[test]
    fn start_signatures_work_without_a_known_length() {
        let mut registry = SignatureRegistry::empty();
        registry.register(Signature::at_start(ImageFormat::Wim, 0, b"MSWIM\0\0\0"));

        let source = UnknownLen(b"MSWIM\0\0\0");
        assert_eq!(
            registry.probe(&source).unwrap(),
            Detection::Unique(ImageFormat::Wim)
        );
    }

    #[test]
    fn short_source_does_not_match() {
        let mut registry = SignatureRegistry::empty();
        registry.register(Signature::at_start(ImageFormat::Wim, 100, b"MSWIM\0\0\0"));

        let source: &[u8] = b"short";
        assert!(registry.probe(&source).unwrap().is_unknown());
    }

    #[test]
    fn io_errors_are_propagated_with_context() {
        let error = SignatureRegistry::builtin().probe(&Failing).unwrap_err();
        match error {
            Error::Io { offset, .. } => assert_eq!(offset, Some(0)),
            other => panic!("expected an I/O error, got {other:?}"),
        }
    }

    #[test]
    fn trait_object_sources_are_accepted() {
        let slice: &[u8] = b"MSWIM\0\0\0";
        let source: &dyn ReadAt = &slice;
        assert_eq!(detect(source).unwrap(), Detection::Unique(ImageFormat::Wim));
    }

    #[test]
    fn registry_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<SignatureRegistry>();
    }
}
