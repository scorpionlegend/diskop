//! Common image interfaces and metadata.
//!
//! The types in this module describe an opened disk image independently of
//! its container format: the format identity, logical size, sector geometry,
//! and image count. Format-specific metadata stays in the container modules.
//!
//! [`Image`] is deliberately small. Capabilities such as block-device access
//! or a file tree are added as separate traits in later phases rather than
//! forced into one interface.

use std::fmt;

/// Identifies a disk-image container format.
///
/// The enum is non-exhaustive: match the formats you handle and provide a
/// fallback. `Raw` covers both `RAW` and `IMG` files, which are plain byte
/// streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageFormat {
    /// An unstructured byte stream (`RAW` or `IMG`).
    Raw,
    /// An ISO 9660 optical image.
    Iso9660,
    /// A Universal Disk Format image.
    Udf,
    /// A Windows Imaging Format archive.
    Wim,
    /// A solid-compressed WIM variant (ESD).
    Esd,
    /// A Virtual Hard Disk image.
    Vhd,
    /// A Virtual Hard Disk v2 image.
    Vhdx,
    /// A QEMU copy-on-write v2 image.
    Qcow2,
}

impl ImageFormat {
    /// Returns the human-readable name of the format.
    ///
    /// # Examples
    ///
    /// ```
    /// use diskop::image::ImageFormat;
    ///
    /// assert_eq!(ImageFormat::Iso9660.name(), "ISO 9660");
    /// assert_eq!(ImageFormat::Vhdx.to_string(), "VHDX");
    /// ```
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Raw => "RAW/IMG",
            Self::Iso9660 => "ISO 9660",
            Self::Udf => "UDF",
            Self::Wim => "WIM",
            Self::Esd => "ESD",
            Self::Vhd => "VHD",
            Self::Vhdx => "VHDX",
            Self::Qcow2 => "QCOW2",
        }
    }
}

impl fmt::Display for ImageFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Metadata describing an opened image.
///
/// Values are owned and format-independent. Optional fields are `None` when
/// the concept does not apply to a format (for example, a WIM has no sector
/// size) or when it is not yet known.
///
/// # Examples
///
/// ```
/// use diskop::image::{ImageFormat, ImageMetadata};
///
/// let metadata = ImageMetadata::new(ImageFormat::Vhd)
///     .with_virtual_size(10 * 1024 * 1024)
///     .with_sector_size(512);
///
/// assert_eq!(metadata.format(), ImageFormat::Vhd);
/// assert_eq!(metadata.sector_size(), Some(512));
/// assert_eq!(metadata.image_count(), None);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageMetadata {
    format: ImageFormat,
    virtual_size: Option<u64>,
    sector_size: Option<u32>,
    image_count: Option<u32>,
}

impl ImageMetadata {
    /// Creates metadata for `format` with no optional properties set.
    #[must_use]
    pub const fn new(format: ImageFormat) -> Self {
        Self {
            format,
            virtual_size: None,
            sector_size: None,
            image_count: None,
        }
    }

    /// Sets the logical size of the image in bytes.
    #[must_use]
    pub const fn with_virtual_size(mut self, size: u64) -> Self {
        self.virtual_size = Some(size);
        self
    }

    /// Sets the logical sector size in bytes.
    #[must_use]
    pub const fn with_sector_size(mut self, size: u32) -> Self {
        self.sector_size = Some(size);
        self
    }

    /// Sets the number of images or indexes in the container.
    #[must_use]
    pub const fn with_image_count(mut self, count: u32) -> Self {
        self.image_count = Some(count);
        self
    }

    /// Returns the container format.
    #[must_use]
    pub const fn format(&self) -> ImageFormat {
        self.format
    }

    /// Returns the logical size in bytes, when known and applicable.
    #[must_use]
    pub const fn virtual_size(&self) -> Option<u64> {
        self.virtual_size
    }

    /// Returns the logical sector size in bytes, when known and applicable.
    #[must_use]
    pub const fn sector_size(&self) -> Option<u32> {
        self.sector_size
    }

    /// Returns the number of images or indexes, when known and applicable.
    #[must_use]
    pub const fn image_count(&self) -> Option<u32> {
        self.image_count
    }
}

/// An opened disk image.
///
/// Implementations expose format-independent metadata. Optional capabilities
/// such as block-device access or a file tree are separate traits added in
/// later phases, so an archive-only format is not forced to pretend it is a
/// block device.
///
/// The trait is object safe and requires [`Send`] and [`Sync`], matching
/// [`ReadAt`](crate::io::ReadAt), so an image can be shared across threads.
///
/// # Examples
///
/// ```
/// use diskop::image::{Image, ImageFormat, ImageMetadata};
///
/// struct RawImage {
///     metadata: ImageMetadata,
/// }
///
/// impl Image for RawImage {
///     fn metadata(&self) -> &ImageMetadata {
///         &self.metadata
///     }
/// }
///
/// let image = RawImage {
///     metadata: ImageMetadata::new(ImageFormat::Raw),
/// };
/// assert_eq!(image.format(), ImageFormat::Raw);
/// ```
pub trait Image: Send + Sync {
    /// Returns metadata describing this image.
    fn metadata(&self) -> &ImageMetadata;

    /// Returns the container format.
    ///
    /// This is equivalent to `self.metadata().format()` and is provided so
    /// callers do not need to reach through the metadata for the common case.
    fn format(&self) -> ImageFormat {
        self.metadata().format()
    }
}

#[cfg(test)]
mod tests {
    use super::{Image, ImageFormat, ImageMetadata};

    #[test]
    fn format_names_and_display() {
        assert_eq!(ImageFormat::Raw.name(), "RAW/IMG");
        assert_eq!(ImageFormat::Iso9660.name(), "ISO 9660");
        assert_eq!(ImageFormat::Udf.name(), "UDF");
        assert_eq!(ImageFormat::Wim.name(), "WIM");
        assert_eq!(ImageFormat::Esd.name(), "ESD");
        assert_eq!(ImageFormat::Vhd.name(), "VHD");
        assert_eq!(ImageFormat::Vhdx.name(), "VHDX");
        assert_eq!(ImageFormat::Qcow2.name(), "QCOW2");
        assert_eq!(ImageFormat::Vhdx.to_string(), "VHDX");
    }

    #[test]
    fn metadata_starts_without_optional_fields() {
        let metadata = ImageMetadata::new(ImageFormat::Wim);
        assert_eq!(metadata.format(), ImageFormat::Wim);
        assert_eq!(metadata.virtual_size(), None);
        assert_eq!(metadata.sector_size(), None);
        assert_eq!(metadata.image_count(), None);
    }

    #[test]
    fn metadata_builders_set_optional_fields() {
        let metadata = ImageMetadata::new(ImageFormat::Vhdx)
            .with_virtual_size(1 << 30)
            .with_sector_size(4096)
            .with_image_count(1);

        assert_eq!(metadata.format(), ImageFormat::Vhdx);
        assert_eq!(metadata.virtual_size(), Some(1 << 30));
        assert_eq!(metadata.sector_size(), Some(4096));
        assert_eq!(metadata.image_count(), Some(1));
    }

    struct MockImage {
        metadata: ImageMetadata,
    }

    impl Image for MockImage {
        fn metadata(&self) -> &ImageMetadata {
            &self.metadata
        }
    }

    #[test]
    fn image_format_defaults_to_metadata() {
        let image = MockImage {
            metadata: ImageMetadata::new(ImageFormat::Qcow2),
        };
        assert_eq!(image.format(), ImageFormat::Qcow2);
    }

    #[test]
    fn image_is_object_safe_and_send_sync() {
        fn assert_send_sync<T: Send + Sync + ?Sized>() {}
        assert_send_sync::<dyn Image>();

        let image: Box<dyn Image> = Box::new(MockImage {
            metadata: ImageMetadata::new(ImageFormat::Raw),
        });
        assert_eq!(image.format(), ImageFormat::Raw);
    }
}
