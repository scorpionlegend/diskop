//! Virtual Hard Disk format support.
//!
//! Fixed VHD files are flat images whose logical disk content is the bytes
//! before the 512-byte footer, plus an optional footer copy at the start.
//! The footer records virtual size, geometry, disk type, timestamp, UUID,
//! saved state, creator fields, and a checksum.

use std::io;

use crate::block::BlockDevice;
use crate::image::{Image, ImageFormat, ImageMetadata};
use crate::io::ReadAt;

const FOOTER_LEN: u64 = 512;
const COOKIE: &[u8; 8] = b"conectix";
const DISK_TYPE_FIXED: u32 = 2;

/// A fixed VHD image.
#[derive(Debug, Clone)]
pub struct VhdImage<S> {
    source: S,
    footer: VhdFooter,
    metadata: ImageMetadata,
}

/// Parsed fixed VHD footer metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct VhdFooter {
    /// Feature flags.
    pub features: u32,
    /// Footer format version.
    pub format_version: u32,
    /// Offset of the header data record.
    pub data_offset: u64,
    /// VHD creation timestamp.
    pub timestamp: u32,
    /// Creator application ID.
    pub creator_application: [u8; 4],
    /// Creator application version.
    pub creator_version: u32,
    /// Creator host operating-system ID.
    pub creator_host_os: [u8; 4],
    /// Virtual disk size in bytes.
    pub virtual_size: u64,
    /// Current disk size in bytes.
    pub current_size: u64,
    /// Legacy CHS disk geometry encoding.
    pub disk_geometry: u32,
    /// VHD disk type.
    pub disk_type: u32,
    /// Stored footer checksum.
    pub checksum: u32,
    /// Unique disk identifier.
    pub unique_id: [u8; 16],
    /// Saved-state indicator.
    pub saved_state: u8,
}

impl<S: ReadAt> VhdImage<S> {
    /// Opens a fixed VHD image over `source`.
    pub fn open(source: S) -> crate::Result<Self> {
        let len = source.len().ok_or_else(|| {
            crate::Error::malformed("opening fixed VHD", "source length is unknown")
        })?;
        if len < FOOTER_LEN {
            return Err(crate::Error::malformed(
                "opening fixed VHD",
                "image is shorter than one 512-byte VHD footer",
            ));
        }

        let footer_offset = len - FOOTER_LEN;
        let mut footer_bytes = [0_u8; 512];
        source
            .read_exact_at(footer_offset, &mut footer_bytes)
            .map_err(|error| crate::Error::io_at("reading VHD footer", footer_offset, error))?;

        let footer = parse_footer(&footer_bytes).map_err(|reason| {
            crate::Error::malformed_at("parsing VHD footer", footer_offset, reason)
        })?;
        if footer.disk_type != DISK_TYPE_FIXED {
            return Err(crate::Error::unsupported(
                "VHD dynamic or differencing disk",
            ));
        }

        let metadata = ImageMetadata::new(ImageFormat::Vhd)
            .with_virtual_size(footer.virtual_size)
            .with_sector_size(512);

        Ok(Self {
            source,
            footer,
            metadata,
        })
    }

    /// Returns parsed footer metadata.
    #[must_use]
    pub fn footer(&self) -> &VhdFooter {
        &self.footer
    }
}

impl<S: ReadAt> ReadAt for VhdImage<S> {
    fn len(&self) -> Option<u64> {
        Some(self.footer.virtual_size)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let virtual_len = self.footer.virtual_size;
        if buf.is_empty() || offset >= virtual_len {
            return Ok(0);
        }
        let remaining = virtual_len - offset;
        let n = (buf.len() as u64).min(remaining);
        let n = usize::try_from(n).unwrap_or(buf.len());
        self.source.read_at(offset, &mut buf[..n])
    }
}

impl<S: ReadAt> BlockDevice for VhdImage<S> {
    fn block_size(&self) -> u32 {
        512
    }

    fn block_count(&self) -> u64 {
        self.footer.virtual_size.div_ceil(512)
    }
}

impl<S: ReadAt> Image for VhdImage<S> {
    fn metadata(&self) -> &ImageMetadata {
        &self.metadata
    }
}

fn parse_footer(bytes: &[u8; 512]) -> Result<VhdFooter, &'static str> {
    if &bytes[0..8] != COOKIE {
        return Err("missing conectix cookie");
    }

    let stored_checksum = u32::from_be_bytes([bytes[64], bytes[65], bytes[66], bytes[67]]);
    let mut checksum_bytes = *bytes;
    checksum_bytes[64..68].fill(0);
    let calculated = checksum_bytes
        .iter()
        .fold(0u32, |acc, &byte| acc.wrapping_add(u32::from(byte)));
    if stored_checksum != calculated {
        return Err("VHD footer checksum mismatch");
    }

    let features = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    let format_version = u32::from_be_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    let data_offset = u64::from_be_bytes([
        bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22], bytes[23],
    ]);
    let timestamp = u32::from_be_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
    let creator_application = [bytes[28], bytes[29], bytes[30], bytes[31]];
    let creator_version = u32::from_be_bytes([bytes[32], bytes[33], bytes[34], bytes[35]]);
    let creator_host_os = [bytes[36], bytes[37], bytes[38], bytes[39]];
    let virtual_size = u64::from_be_bytes([
        bytes[40], bytes[41], bytes[42], bytes[43], bytes[44], bytes[45], bytes[46], bytes[47],
    ]);
    let current_size = u64::from_be_bytes([
        bytes[48], bytes[49], bytes[50], bytes[51], bytes[52], bytes[53], bytes[54], bytes[55],
    ]);
    let disk_geometry = u32::from_be_bytes([bytes[56], bytes[57], bytes[58], bytes[59]]);
    let disk_type = u32::from_be_bytes([bytes[60], bytes[61], bytes[62], bytes[63]]);
    let mut unique_id = [0_u8; 16];
    unique_id.copy_from_slice(&bytes[68..84]);
    let saved_state = bytes[84];

    Ok(VhdFooter {
        features,
        format_version,
        data_offset,
        timestamp,
        creator_application,
        creator_version,
        creator_host_os,
        virtual_size,
        current_size,
        disk_geometry,
        disk_type,
        checksum: stored_checksum,
        unique_id,
        saved_state,
    })
}

#[cfg(test)]
mod tests {
    use super::{FOOTER_LEN, VhdImage};
    use crate::block::BlockDevice;
    use crate::io::ReadAt;

    fn fixed_vhd(size: u64) -> Vec<u8> {
        let len = usize::try_from(size).unwrap() + 512;
        let mut data = vec![0_u8; len];
        let len = data.len();
        let footer = &mut data[len - 512..];
        footer[..8].copy_from_slice(b"conectix");
        footer[8..12].copy_from_slice(&2u32.to_be_bytes());
        footer[12..16].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        footer[16..24].copy_from_slice(&0xFFFF_FFFF_FFFF_FFFFu64.to_be_bytes());
        footer[40..48].copy_from_slice(&size.to_be_bytes());
        footer[48..56].copy_from_slice(&size.to_be_bytes());
        footer[60..64].copy_from_slice(&2u32.to_be_bytes());

        let mut checksum_bytes = footer.to_vec();
        checksum_bytes[64..68].fill(0);
        let checksum = checksum_bytes
            .iter()
            .fold(0u32, |acc, &byte| acc.wrapping_add(u32::from(byte)));
        footer[64..68].copy_from_slice(&checksum.to_be_bytes());
        data
    }

    #[test]
    fn opens_fixed_vhd_and_inspects_footer() {
        let data = fixed_vhd(4096);
        let image = VhdImage::open(data.as_slice()).unwrap();
        assert_eq!(image.footer().disk_type, 2);
        assert_eq!(image.footer().virtual_size, 4096);
        assert_eq!(image.len(), Some(4096));
        assert_eq!(image.block_size(), 512);
        assert_eq!(image.block_count(), 8);
    }

    #[test]
    fn reads_fixed_vhd_content() {
        let mut data = fixed_vhd(4096);
        data[100..104].copy_from_slice(b"data");
        let image = VhdImage::open(data.as_slice()).unwrap();

        let mut buf = [0_u8; 4];
        image.read_exact_at(100, &mut buf).unwrap();
        assert_eq!(&buf, b"data");
    }

    #[test]
    fn rejects_short_image() {
        let data = vec![0_u8; 511];
        assert!(VhdImage::open(data.as_slice()).is_err());
    }

    #[test]
    fn rejects_missing_cookie() {
        let mut data = fixed_vhd(512);
        data[512..520].copy_from_slice(b"wrong!!!");
        assert!(VhdImage::open(data.as_slice()).is_err());
    }

    #[test]
    fn rejects_dynamic_vhd() {
        let mut data = fixed_vhd(512);
        let footer_offset = data.len() - usize::try_from(FOOTER_LEN).unwrap();
        data[footer_offset + 60..footer_offset + 64].copy_from_slice(&3u32.to_be_bytes());
        // Recalculate checksum after changing disk type.
        let footer_offset = data.len() - 512;
        data[footer_offset + 64..footer_offset + 68].fill(0);
        let checksum = data[footer_offset..footer_offset + 512]
            .iter()
            .fold(0u32, |acc, &byte| acc.wrapping_add(u32::from(byte)));
        data[footer_offset + 64..footer_offset + 68].copy_from_slice(&checksum.to_be_bytes());
        assert!(VhdImage::open(data.as_slice()).is_err());
    }
}
