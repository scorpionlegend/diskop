//! Shared error types.
//!
//! All fallible public APIs return [`Result`] with an [`Error`] that carries
//! context about the operation and, when known, the offending offset and the
//! underlying cause.
//!
//! Errors fall into five categories:
//!
//! - **I/O** - the underlying byte source failed ([`Error::Io`]).
//! - **Malformed image** - a structure is invalid or inconsistent
//!   ([`Error::MalformedImage`]).
//! - **Unsupported** - a recognized feature is not implemented
//!   ([`Error::Unsupported`]).
//! - **Limit exceeded** - a configured resource bound was hit
//!   ([`Error::LimitExceeded`]).
//! - **Invalid argument** - the caller supplied something impossible
//!   ([`Error::InvalidArgument`]).
//!
//! [`Error`] is non-exhaustive: match the variants you handle and provide a
//! fallback. Diskop does not depend on an error-derive crate; [`Display`] and
//! [`std::error::Error`] are implemented by hand.
//!
//! [`Display`]: std::fmt::Display

use std::borrow::Cow;
use std::fmt;

/// The shared error type for Diskop.
///
/// Construct values with the associated helper methods such as
/// [`Error::malformed_at`] or [`Error::limit_exceeded`]. Variant fields are
/// public for inspection, but the enum and its variants are non-exhaustive so
/// they can evolve without breaking callers.
///
/// # Examples
///
/// ```
/// use diskop::Error;
///
/// let err = Error::unsupported("VHDX log replay");
/// assert_eq!(err.to_string(), "unsupported feature: VHDX log replay");
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// An underlying byte source failed.
    #[non_exhaustive]
    Io {
        /// The operation that was being attempted.
        context: &'static str,
        /// Byte offset of the failed operation, when known.
        offset: Option<u64>,
        /// The underlying I/O error.
        source: std::io::Error,
    },

    /// An image structure is malformed or inconsistent.
    #[non_exhaustive]
    MalformedImage {
        /// The operation that was being attempted.
        context: &'static str,
        /// Byte offset of the offending structure, when known.
        offset: Option<u64>,
        /// What is wrong with the image.
        reason: Cow<'static, str>,
    },

    /// A recognized feature is not supported.
    #[non_exhaustive]
    Unsupported {
        /// The feature, including the format or variant when relevant.
        feature: Cow<'static, str>,
    },

    /// A configured resource limit was exceeded.
    #[non_exhaustive]
    LimitExceeded {
        /// Name of the limit, matching the `Limits` field where possible.
        limit: &'static str,
        /// The requested or observed amount.
        requested: u64,
        /// The maximum allowed amount.
        allowed: u64,
    },

    /// A caller-supplied argument is invalid.
    #[non_exhaustive]
    InvalidArgument {
        /// Description of the invalid argument.
        message: Cow<'static, str>,
    },
}

impl Error {
    /// Creates an I/O error with operation context and no offset.
    #[must_use]
    pub fn io(context: &'static str, source: std::io::Error) -> Self {
        Self::Io {
            context,
            offset: None,
            source,
        }
    }

    /// Creates an I/O error that occurred at `offset` while performing
    /// `context`.
    #[must_use]
    pub fn io_at(context: &'static str, offset: u64, source: std::io::Error) -> Self {
        Self::Io {
            context,
            offset: Some(offset),
            source,
        }
    }

    /// Creates a malformed-image error with operation context and no offset.
    #[must_use]
    pub fn malformed(context: &'static str, reason: impl Into<Cow<'static, str>>) -> Self {
        Self::MalformedImage {
            context,
            offset: None,
            reason: reason.into(),
        }
    }

    /// Creates a malformed-image error at `offset` while performing
    /// `context`.
    #[must_use]
    pub fn malformed_at(
        context: &'static str,
        offset: u64,
        reason: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self::MalformedImage {
            context,
            offset: Some(offset),
            reason: reason.into(),
        }
    }

    /// Creates an unsupported-feature error.
    #[must_use]
    pub fn unsupported(feature: impl Into<Cow<'static, str>>) -> Self {
        Self::Unsupported {
            feature: feature.into(),
        }
    }

    /// Creates a limit-exceeded error.
    ///
    /// `requested` is the requested or observed amount and `allowed` is the
    /// configured maximum. `limit` should match the corresponding `Limits`
    /// field name.
    #[must_use]
    pub fn limit_exceeded(limit: &'static str, requested: u64, allowed: u64) -> Self {
        Self::LimitExceeded {
            limit,
            requested,
            allowed,
        }
    }

    /// Creates an invalid-argument error.
    #[must_use]
    pub fn invalid_argument(message: impl Into<Cow<'static, str>>) -> Self {
        Self::InvalidArgument {
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io {
                context,
                offset,
                source,
            } => {
                write!(f, "I/O error while {context}")?;
                fmt_offset(f, *offset)?;
                write!(f, ": {source}")
            }
            Self::MalformedImage {
                context,
                offset,
                reason,
            } => {
                write!(f, "malformed image while {context}")?;
                fmt_offset(f, *offset)?;
                write!(f, ": {reason}")
            }
            Self::Unsupported { feature } => write!(f, "unsupported feature: {feature}"),
            Self::LimitExceeded {
                limit,
                requested,
                allowed,
            } => write!(
                f,
                "limit `{limit}` exceeded: requested {requested}, allowed {allowed}"
            ),
            Self::InvalidArgument { message } => write!(f, "invalid argument: {message}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

fn fmt_offset(f: &mut fmt::Formatter<'_>, offset: Option<u64>) -> fmt::Result {
    offset.map_or(Ok(()), |offset| write!(f, " at offset {offset:#x}"))
}

/// Result type used by Diskop APIs.
///
/// # Examples
///
/// ```
/// use diskop::{Error, Result};
///
/// fn validate_sector_size(size: u32) -> Result<()> {
///     if size == 512 || size == 4096 {
///         Ok(())
///     } else {
///         Err(Error::invalid_argument("sector size must be 512 or 4096"))
///     }
/// }
///
/// assert!(validate_sector_size(4096).is_ok());
/// assert!(validate_sector_size(1024).is_err());
/// ```
pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::{Error, Result};

    fn io_error() -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "unexpected end of file")
    }

    #[test]
    fn io_error_display_includes_context_and_offset() {
        let err = Error::io_at("reading VHD footer", 512, io_error());
        let text = err.to_string();
        assert!(text.contains("I/O error"));
        assert!(text.contains("reading VHD footer"));
        assert!(text.contains("0x200"));
        assert!(text.contains("unexpected end of file"));
    }

    #[test]
    fn io_error_without_offset_omits_offset() {
        let err = Error::io("opening image", io_error());
        assert!(!err.to_string().contains("offset"));
    }

    #[test]
    fn malformed_error_display_includes_reason() {
        let err = Error::malformed_at("parsing GPT header", 1024, "entry array CRC mismatch");
        let text = err.to_string();
        assert!(text.contains("malformed image"));
        assert!(text.contains("parsing GPT header"));
        assert!(text.contains("0x400"));
        assert!(text.contains("entry array CRC mismatch"));
    }

    #[test]
    fn unsupported_error_display() {
        let err = Error::unsupported("VHDX log replay");
        assert_eq!(err.to_string(), "unsupported feature: VHDX log replay");
    }

    #[test]
    fn limit_error_display() {
        let err = Error::limit_exceeded("max_metadata_bytes", 2048, 1024);
        assert_eq!(
            err.to_string(),
            "limit `max_metadata_bytes` exceeded: requested 2048, allowed 1024"
        );
    }

    #[test]
    fn invalid_argument_display() {
        let err = Error::invalid_argument("sector size must be 512 or 4096");
        assert_eq!(
            err.to_string(),
            "invalid argument: sector size must be 512 or 4096"
        );
    }

    #[test]
    fn source_is_only_present_for_io() {
        let io = Error::io("reading", io_error());
        assert!(std::error::Error::source(&io).is_some());

        let other = Error::unsupported("test");
        assert!(std::error::Error::source(&other).is_none());
    }

    #[test]
    fn result_alias_defaults_to_error() {
        fn fails() -> Result<()> {
            Err(Error::invalid_argument("bad sector size"))
        }
        assert!(fails().is_err());
    }

    #[test]
    fn dynamic_reasons_are_supported() {
        let err = Error::malformed("parsing header", format!("bad value at {}", 42));
        assert!(err.to_string().contains("bad value at 42"));
    }

    #[test]
    fn error_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Error>();
    }
}
