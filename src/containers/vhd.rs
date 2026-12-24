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
use crate::limits::Limits;

const FOOTER_LEN: u64 = 512;
const COOKIE: &[u8; 8] = b"conectix";
const DISK_TYPE_FIXED: u32 = 2;
const DISK_TYPE_DYNAMIC: u32 = 3;
const DYNAMIC_COOKIE: &[u8; 8] = b"cxsparse";
const UINT32_MAX: u32 = u32::MAX;

/// Identifies whether a VHD is fixed or dynamically allocated.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum VhdKind {
    /// A flat byte-for-byte fixed VHD.
    Fixed,
    /// A dynamically allocated VHD with BAT and sector bitmaps.
    Dynamic,
}

/// Parsed dynamic VHD header metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct DynamicVhdHeader {
    /// Absolute offset of the dynamic-header record.
    pub data_offset: u64,
    /// Absolute offset of the block allocation table.
    pub table_offset: u64,
    /// Dynamic-header format version.
    pub header_version: u32,
    /// Maximum BAT entry count.
    pub max_table_entries: u32,
    /// Dynamic block size in bytes.
    pub block_size: u32,
    /// Stored dynamic-header checksum.
    pub checksum: u32,
    /// Parent UUID for differencing disks.
    pub parent_uuid: [u8; 16],
}
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
struct DynamicVhd {
    header: DynamicVhdHeader,
    bat: Vec<u32>,
}

/// A fixed or dynamic VHD image.
#[derive(Debug, Clone)]
pub struct VhdImage<S> {
    source: S,
    footer: VhdFooter,
    metadata: ImageMetadata,
    kind: VhdKind,
    dynamic: Option<DynamicVhd>,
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
    /// Opens a fixed or dynamic VHD image with default resource limits.
    pub fn open(source: S) -> crate::Result<Self> {
        let limits = Limits::default();
        Self::open_with_limits(source, &limits)
    }

    /// Opens a fixed or dynamic VHD image with explicit resource limits.
    pub fn open_with_limits(source: S, limits: &Limits) -> crate::Result<Self> {
        let len = source
            .len()
            .ok_or_else(|| crate::Error::malformed("opening VHD", "source length is unknown"))?;
        if len < FOOTER_LEN {
            return Err(crate::Error::malformed(
                "opening VHD",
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

        let metadata = ImageMetadata::new(ImageFormat::Vhd)
            .with_virtual_size(footer.virtual_size)
            .with_sector_size(512);

        match footer.disk_type {
            DISK_TYPE_FIXED => {
                let expected = footer.virtual_size.checked_add(FOOTER_LEN).ok_or_else(|| {
                    crate::Error::malformed("opening fixed VHD", "fixed VHD size overflows u64")
                })?;
                if len < expected {
                    return Err(crate::Error::malformed(
                        "opening fixed VHD",
                        "fixed VHD source is shorter than virtual size plus footer",
                    ));
                }
                Ok(Self {
                    source,
                    footer,
                    metadata,
                    kind: VhdKind::Fixed,
                    dynamic: None,
                })
            }
            DISK_TYPE_DYNAMIC => {
                let dynamic = parse_dynamic(&source, &footer, len, limits)?;
                Ok(Self {
                    source,
                    footer,
                    metadata,
                    kind: VhdKind::Dynamic,
                    dynamic: Some(dynamic),
                })
            }
            4 => Err(crate::Error::unsupported("VHD differencing disk")),
            other => Err(crate::Error::unsupported(format!("VHD disk type {other}"))),
        }
    }

    /// Returns parsed footer metadata.
    #[must_use]
    pub fn footer(&self) -> &VhdFooter {
        &self.footer
    }

    /// Returns the VHD variant.
    #[must_use]
    pub fn kind(&self) -> &VhdKind {
        &self.kind
    }

    /// Returns dynamic-header metadata for dynamic VHDs.
    #[must_use]
    pub fn dynamic_header(&self) -> Option<&DynamicVhdHeader> {
        self.dynamic.as_ref().map(|dynamic| &dynamic.header)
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

        match self.kind {
            VhdKind::Fixed => {
                let remaining = virtual_len - offset;
                let n = u64::try_from(buf.len()).unwrap_or(u64::MAX).min(remaining);
                let n = usize::try_from(n).unwrap_or(buf.len());
                self.source.read_at(offset, &mut buf[..n])
            }
            VhdKind::Dynamic => read_dynamic_at(self, offset, buf),
        }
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

#[allow(clippy::too_many_lines)] // bounded sector/bitmap loop for dynamic VHD reads
fn read_dynamic_at<S: ReadAt>(
    image: &VhdImage<S>,
    offset: u64,
    buf: &mut [u8],
) -> io::Result<usize> {
    let dynamic = image.dynamic.as_ref().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "missing dynamic VHD metadata")
    })?;
    let block_size = u64::from(dynamic.header.block_size);
    if block_size < 512 || block_size % 512 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid dynamic VHD block size",
        ));
    }

    let sectors_per_block = block_size / 512;
    let bitmap_size = sectors_per_block
        .div_ceil(8)
        .div_ceil(512)
        .checked_mul(512)
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "sector bitmap size overflow")
        })?;

    let virtual_len = image.footer.virtual_size;
    let requested = u64::try_from(buf.len())
        .unwrap_or(u64::MAX)
        .min(virtual_len - offset);
    let mut written = 0_u64;

    while written < requested {
        let position = offset.checked_add(written).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "VHD virtual offset overflow")
        })?;
        let sector_offset = position % 512;
        let sector_index = position / 512;
        let sector_in_block = sector_index % sectors_per_block;
        let block_index = sector_index / sectors_per_block;

        let bat_entry = usize::try_from(block_index)
            .ok()
            .and_then(|index| dynamic.bat.get(index).copied());
        let Some(bat_entry) = bat_entry else {
            let chunk = (512 - sector_offset).min(requested - written);
            let start = usize::try_from(written).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "VHD output offset overflow")
            })?;
            let chunk_len = usize::try_from(chunk).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "VHD chunk length overflow")
            })?;
            buf[start..start + chunk_len].fill(0);
            written += chunk;
            continue;
        };
        if bat_entry == UINT32_MAX {
            let chunk = (512 - sector_offset).min(requested - written);
            let start = usize::try_from(written).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "VHD output offset overflow")
            })?;
            let chunk_len = usize::try_from(chunk).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "VHD chunk length overflow")
            })?;
            buf[start..start + chunk_len].fill(0);
            written += chunk;
            continue;
        }

        let block_offset = u64::from(bat_entry).checked_mul(512).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "VHD block offset overflow")
        })?;
        let bitmap_len = usize::try_from(bitmap_size).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "sector bitmap size overflow")
        })?;
        let mut bitmap = vec![0_u8; bitmap_len];
        image
            .source
            .read_exact_at(block_offset, &mut bitmap)
            .map_err(|error| {
                io::Error::new(error.kind(), format!("reading VHD sector bitmap: {error}"))
            })?;

        let byte_index = sector_in_block / 8;
        let bit_index = sector_in_block % 8;
        let allocated = bitmap
            .get(byte_index as usize)
            .is_some_and(|byte| byte & (1 << (7 - bit_index)) != 0);

        let chunk = (512 - sector_offset).min(requested - written);
        let start = usize::try_from(written).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "VHD output offset overflow")
        })?;
        let chunk_len = usize::try_from(chunk).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidInput, "VHD chunk length overflow")
        })?;
        if allocated {
            let data_offset = block_offset
                .checked_add(bitmap_size)
                .and_then(|base| base.checked_add(sector_in_block * 512))
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "VHD data offset overflow")
                })?;
            let mut sector = [0_u8; 512];
            image
                .source
                .read_exact_at(data_offset, &mut sector)
                .map_err(|error| {
                    io::Error::new(error.kind(), format!("reading VHD sector: {error}"))
                })?;
            let sector_start = sector_offset as usize;
            buf[start..start + chunk_len]
                .copy_from_slice(&sector[sector_start..sector_start + chunk_len]);
        } else {
            buf[start..start + chunk_len].fill(0);
        }
        written += chunk;
    }

    usize::try_from(written).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "VHD bytes written overflow usize",
        )
    })
}

#[allow(clippy::too_many_lines)] // format parser: header, limits, and BAT are one bounded operation
fn parse_dynamic<S: ReadAt>(
    source: &S,
    footer: &VhdFooter,
    source_len: u64,
    limits: &Limits,
) -> crate::Result<DynamicVhd> {
    if footer.data_offset >= source_len || footer.data_offset == u64::MAX {
        return Err(crate::Error::malformed_at(
            "parsing dynamic VHD",
            footer.data_offset,
            "dynamic header offset is outside the image",
        ));
    }

    let mut header_bytes = [0_u8; 1024];
    source
        .read_exact_at(footer.data_offset, &mut header_bytes)
        .map_err(|error| {
            crate::Error::io_at("reading dynamic VHD header", footer.data_offset, error)
        })?;

    if &header_bytes[0..8] != DYNAMIC_COOKIE {
        return Err(crate::Error::malformed_at(
            "parsing dynamic VHD header",
            footer.data_offset,
            "missing cxsparse dynamic-header cookie",
        ));
    }

    let mut checksum_bytes = header_bytes;
    checksum_bytes[36..40].fill(0);
    let stored_checksum = u32::from_be_bytes([
        header_bytes[36],
        header_bytes[37],
        header_bytes[38],
        header_bytes[39],
    ]);
    let calculated = checksum_bytes
        .iter()
        .fold(0u32, |acc, &byte| acc.wrapping_add(u32::from(byte)));
    if calculated != stored_checksum {
        return Err(crate::Error::malformed_at(
            "parsing dynamic VHD header",
            footer.data_offset + 36,
            "dynamic VHD header checksum mismatch",
        ));
    }

    let table_offset = u64::from_be_bytes([
        header_bytes[16],
        header_bytes[17],
        header_bytes[18],
        header_bytes[19],
        header_bytes[20],
        header_bytes[21],
        header_bytes[22],
        header_bytes[23],
    ]);
    let header_version = u32::from_be_bytes([
        header_bytes[24],
        header_bytes[25],
        header_bytes[26],
        header_bytes[27],
    ]);
    let max_table_entries = u32::from_be_bytes([
        header_bytes[28],
        header_bytes[29],
        header_bytes[30],
        header_bytes[31],
    ]);
    let block_size = u32::from_be_bytes([
        header_bytes[32],
        header_bytes[33],
        header_bytes[34],
        header_bytes[35],
    ]);
    let mut parent_uuid = [0_u8; 16];
    parent_uuid.copy_from_slice(&header_bytes[40..56]);

    if block_size < 512 || block_size % 512 != 0 {
        return Err(crate::Error::malformed_at(
            "parsing dynamic VHD header",
            footer.data_offset + 32,
            "dynamic VHD block size is not a positive multiple of 512",
        ));
    }

    let sectors_per_block = u64::from(block_size) / 512;
    let required_entries = footer.virtual_size.div_ceil(u64::from(block_size));
    if u64::from(max_table_entries) < required_entries {
        return Err(crate::Error::malformed_at(
            "parsing dynamic VHD header",
            footer.data_offset + 28,
            "dynamic VHD BAT has fewer entries than required",
        ));
    }

    let bat_bytes = u64::from(max_table_entries).checked_mul(4).ok_or_else(|| {
        crate::Error::malformed("parsing dynamic VHD BAT", "BAT size overflows u64")
    })?;
    if bat_bytes > limits.max_metadata_bytes {
        return Err(crate::Error::limit_exceeded(
            "max_metadata_bytes",
            bat_bytes,
            limits.max_metadata_bytes,
        ));
    }
    let bat_end = table_offset.checked_add(bat_bytes);
    if table_offset >= source_len
        || bat_end.is_none()
        || bat_end.is_some_and(|end| end > source_len)
    {
        return Err(crate::Error::malformed_at(
            "parsing dynamic VHD BAT",
            table_offset,
            "dynamic VHD BAT is outside the image",
        ));
    }

    let bat_len = usize::try_from(bat_bytes).map_err(|_| {
        crate::Error::malformed("parsing dynamic VHD BAT", "BAT size does not fit in usize")
    })?;
    let mut bat_bytes_raw = vec![0_u8; bat_len];
    source
        .read_exact_at(table_offset, &mut bat_bytes_raw)
        .map_err(|error| crate::Error::io_at("reading dynamic VHD BAT", table_offset, error))?;

    let mut bat = Vec::with_capacity(max_table_entries as usize);
    for chunk in bat_bytes_raw.chunks_exact(4) {
        bat.push(u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }

    let bitmap_bytes = sectors_per_block.div_ceil(8);
    let bitmap_bytes = bitmap_bytes.div_ceil(512).checked_mul(512).ok_or_else(|| {
        crate::Error::malformed("parsing dynamic VHD", "sector bitmap size overflows u64")
    })?;

    let dynamic_header = DynamicVhdHeader {
        data_offset: footer.data_offset,
        table_offset,
        header_version,
        max_table_entries,
        block_size,
        checksum: stored_checksum,
        parent_uuid,
    };

    let _ = (sectors_per_block, bitmap_bytes);
    Ok(DynamicVhd {
        header: dynamic_header,
        bat,
    })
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
    use super::{FOOTER_LEN, VhdImage, VhdKind};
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
    fn opens_dynamic_vhd_and_reads_allocated_sector() {
        let mut data = vec![0_u8; 3584];

        // Dynamic header at 512 bytes.
        data[512..520].copy_from_slice(b"cxsparse");
        data[528..536].copy_from_slice(&1536u64.to_be_bytes());
        data[540..544].copy_from_slice(&1u32.to_be_bytes());
        data[544..548].copy_from_slice(&512u32.to_be_bytes());
        data[536..540].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        data[548..552].copy_from_slice(&0u32.to_be_bytes());
        let mut header_crc = data[512..1536].to_vec();
        header_crc[36..40].fill(0);
        let checksum = header_crc
            .iter()
            .fold(0u32, |acc, &byte| acc.wrapping_add(u32::from(byte)));
        data[548..552].copy_from_slice(&checksum.to_be_bytes());

        // BAT entry 0 points at block LBA 4 (2048 bytes).
        data[1536..1540].copy_from_slice(&4u32.to_be_bytes());

        // Sector bitmap marks sector 0 allocated.
        data[2048] = 0x80;
        data[2560..2564].copy_from_slice(b"dyn!");

        // Footer at the end.
        let footer = &mut data[3072..3584];
        footer[..8].copy_from_slice(b"conectix");
        footer[12..16].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        footer[16..24].copy_from_slice(&512u64.to_be_bytes());
        footer[40..48].copy_from_slice(&512u64.to_be_bytes());
        footer[48..56].copy_from_slice(&512u64.to_be_bytes());
        footer[60..64].copy_from_slice(&3u32.to_be_bytes());
        footer[64..68].fill(0);
        let checksum = footer
            .iter()
            .fold(0u32, |acc, &byte| acc.wrapping_add(u32::from(byte)));
        footer[64..68].copy_from_slice(&checksum.to_be_bytes());

        let image = VhdImage::open(data.as_slice()).unwrap();
        assert_eq!(image.kind(), &VhdKind::Dynamic);
        assert_eq!(image.footer().disk_type, 3);
        assert_eq!(image.footer().virtual_size, 512);

        let mut buf = [0_u8; 4];
        image.read_exact_at(0, &mut buf).unwrap();
        assert_eq!(&buf, b"dyn!");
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
