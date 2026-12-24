//! Shared synthetic fixture builders for integration tests.
//!
//! These helpers assemble minimal, purpose-specific images. They are not
//! format implementations: a fixture containing the WIM magic is not a valid
//! WIM. See `testdata/README.md` for the fixture policy.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// A growable byte buffer used to assemble synthetic images.
#[derive(Debug, Clone, Default)]
pub struct Fixture {
    bytes: Vec<u8>,
}

impl Fixture {
    /// Creates an empty fixture.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a zero-filled fixture of `len` bytes.
    #[must_use]
    pub fn zeroed(len: usize) -> Self {
        Self {
            bytes: vec![0; len],
        }
    }

    /// Returns the current length in bytes.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Returns `true` if the fixture has no bytes.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Writes `data` at `offset`, zero-extending the fixture if needed.
    pub fn write(&mut self, offset: usize, data: &[u8]) -> &mut Self {
        let end = offset
            .checked_add(data.len())
            .expect("fixture offset overflow");
        if self.bytes.len() < end {
            self.bytes.resize(end, 0);
        }
        self.bytes[offset..end].copy_from_slice(data);
        self
    }

    /// Writes a single byte.
    pub fn write_u8(&mut self, offset: usize, value: u8) -> &mut Self {
        self.write(offset, &[value])
    }

    /// Writes a little-endian `u16`.
    pub fn write_u16_le(&mut self, offset: usize, value: u16) -> &mut Self {
        self.write(offset, &value.to_le_bytes())
    }

    /// Writes a big-endian `u16`.
    pub fn write_u16_be(&mut self, offset: usize, value: u16) -> &mut Self {
        self.write(offset, &value.to_be_bytes())
    }

    /// Writes a little-endian `u32`.
    pub fn write_u32_le(&mut self, offset: usize, value: u32) -> &mut Self {
        self.write(offset, &value.to_le_bytes())
    }

    /// Writes a big-endian `u32`.
    pub fn write_u32_be(&mut self, offset: usize, value: u32) -> &mut Self {
        self.write(offset, &value.to_be_bytes())
    }

    /// Writes a little-endian `u64`.
    pub fn write_u64_le(&mut self, offset: usize, value: u64) -> &mut Self {
        self.write(offset, &value.to_le_bytes())
    }

    /// Writes a big-endian `u64`.
    pub fn write_u64_be(&mut self, offset: usize, value: u64) -> &mut Self {
        self.write(offset, &value.to_be_bytes())
    }

    /// Ensures the fixture is at least `len` bytes, zero-filling the tail.
    pub fn pad_to(&mut self, len: usize) -> &mut Self {
        if self.bytes.len() < len {
            self.bytes.resize(len, 0);
        }
        self
    }

    /// Creates a deterministic pseudo-random fixture.
    ///
    /// The sequence is generated with xorshift64 and is not suitable for
    /// cryptographic use.
    #[must_use]
    pub fn pseudo_random(len: usize, seed: u64) -> Self {
        let mut state = seed.max(1);
        let mut bytes = Vec::with_capacity(len);
        for _ in 0..len {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            bytes.push(state.to_le_bytes()[0]);
        }
        Self { bytes }
    }

    /// Returns the assembled bytes.
    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        &self.bytes
    }

    /// Consumes the fixture and returns the assembled bytes.
    #[must_use]
    pub fn into_vec(self) -> Vec<u8> {
        self.bytes
    }
}

/// Builds a fixture containing the WIM detection magic. Not a valid WIM.
#[must_use]
pub fn wim_signature() -> Fixture {
    let mut fixture = Fixture::new();
    fixture.write(0, b"MSWIM\0\0\0");
    fixture
}

/// Builds a fixture containing the VHDX detection magic. Not a valid VHDX.
#[must_use]
pub fn vhdx_signature() -> Fixture {
    let mut fixture = Fixture::new();
    fixture.write(0, b"vhdxfile");
    fixture
}

/// Builds a fixture containing the QCOW2 detection magic. Not a valid QCOW2.
#[must_use]
pub fn qcow2_signature() -> Fixture {
    let mut fixture = Fixture::new();
    fixture.write(0, b"QFI\xfb");
    fixture
}

/// Builds a zero-filled image of `len` bytes with a VHD footer cookie.
///
/// The cookie starts 512 bytes before the end. Not a valid VHD.
#[must_use]
pub fn vhd_footer_signature(len: usize) -> Fixture {
    let len = len.max(512);
    let mut fixture = Fixture::zeroed(len);
    fixture.write(len - 512, b"conectix");
    fixture
}

/// Builds a fixture containing the ISO 9660 primary volume descriptor magic.
///
/// Not a valid ISO image.
#[must_use]
pub fn iso9660_signature() -> Fixture {
    let mut fixture = Fixture::new();
    fixture.write(0x8001, b"CD001");
    fixture
}

/// Builds a fixture containing a UDF NSR descriptor in `slot`.
///
/// Slot 0 starts at byte 32768 and each slot is 2048 bytes. Not a valid UDF
/// image.
#[must_use]
pub fn udf_signature(slot: u64) -> Fixture {
    let offset = 0x8000 + slot * 2048 + 1;
    let offset = usize::try_from(offset).expect("UDF slot offset fits in usize");
    let mut fixture = Fixture::new();
    fixture.write(offset, b"NSR02");
    fixture
}

/// Builds a fixture with both ISO 9660 and UDF detection magics.
///
/// Not a valid hybrid image.
#[must_use]
pub fn hybrid_iso_udf_signature() -> Fixture {
    let mut fixture = iso9660_signature();
    fixture.write(0x8801, b"NSR03");
    fixture
}

/// Calculates CRC32 using the GPT/UEFI IEEE polynomial.
#[must_use]
pub fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = 0_u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    crc ^ 0xFFFF_FFFF
}

/// Builds a minimal synthetic MBR with one primary Linux partition.
#[must_use]
pub fn mbr_fixture() -> Fixture {
    let mut fixture = Fixture::zeroed(512);
    fixture.write_u8(446 + 4, 0x83);
    fixture.write_u32_le(446 + 8, 2048);
    fixture.write_u32_le(446 + 12, 4096);
    fixture.write_u16_le(510, 0xAA55);
    fixture
}

/// Builds a synthetic MBR with an extended partition plus a two-EBR chain.
#[must_use]
pub fn ebr_fixture() -> Fixture {
    let mut fixture = Fixture::zeroed(8 * 512);

    fixture.write_u8(446 + 4, 0x0F);
    fixture.write_u32_le(446 + 8, 1);
    fixture.write_u32_le(446 + 12, 7);

    let first = 512;
    fixture.write_u8(first + 446 + 4, 0x83);
    fixture.write_u32_le(first + 446 + 8, 1);
    fixture.write_u32_le(first + 446 + 12, 10);
    fixture.write_u8(first + 446 + 16 + 4, 0x0F);
    fixture.write_u32_le(first + 446 + 16 + 8, 1);
    fixture.write_u32_le(first + 446 + 16 + 12, 100);
    fixture.write_u16_le(first + 510, 0xAA55);

    let second = 2 * 512;
    fixture.write_u8(second + 446 + 4, 0x83);
    fixture.write_u32_le(second + 446 + 8, 2);
    fixture.write_u32_le(second + 446 + 12, 20);
    fixture.write_u16_le(second + 510, 0xAA55);

    fixture.write_u16_le(510, 0xAA55);
    fixture
}

/// Builds a minimal synthetic GPT disk with a primary header and one entry.
#[must_use]
pub fn gpt_fixture() -> Fixture {
    let mut fixture = Fixture::zeroed(4 * 512);

    let header = 512;
    fixture.write(header, b"EFI PART");
    fixture.write_u32_le(header + 8, 0x0001_0000);
    fixture.write_u32_le(header + 12, 92);
    fixture.write_u64_le(header + 24, 1);
    fixture.write_u64_le(header + 32, 3);
    fixture.write_u64_le(header + 40, 34);
    fixture.write_u64_le(header + 48, 62);
    fixture.write(header + 56, &[0x11; 16]);
    fixture.write_u64_le(header + 72, 2);
    fixture.write_u32_le(header + 80, 4);
    fixture.write_u32_le(header + 84, 128);

    let entry_array = 2 * 512;
    fixture.write(entry_array, &[0x22; 16]);
    fixture.write(entry_array + 16, &[0x33; 16]);
    fixture.write_u64_le(entry_array + 32, 34);
    fixture.write_u64_le(entry_array + 40, 43);
    fixture.write_u64_le(entry_array + 48, 1 << 60);

    let mut name = Vec::new();
    for unit in "Data".encode_utf16() {
        name.extend_from_slice(&unit.to_le_bytes());
    }
    fixture.write(entry_array + 56, &name);

    let entry_crc = crc32_ieee(&fixture.as_slice()[entry_array..entry_array + 4 * 128]);
    fixture.write_u32_le(header + 88, entry_crc);

    let mut header_bytes = fixture.as_slice()[header..header + 92].to_vec();
    header_bytes[16..20].copy_from_slice(&0u32.to_le_bytes());
    let header_crc = crc32_ieee(&header_bytes);
    fixture.write_u32_le(header + 16, header_crc);

    fixture
}

/// A uniquely named temporary file removed on drop.
#[derive(Debug)]
pub struct TempImage {
    path: PathBuf,
}

impl TempImage {
    /// Writes `contents` to a new temporary file.
    #[must_use]
    pub fn new(contents: &[u8]) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("diskop-fixture-{}-{id}.img", std::process::id()));
        std::fs::write(&path, contents).expect("write temporary fixture");
        Self { path }
    }

    /// Returns the path of the temporary file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempImage {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}
