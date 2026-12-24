//! Format-specific disk-image implementations.
//!
//! Each container implements the common interfaces from [`crate::image`] and
//! exposes only the capabilities its format genuinely supports.
//!
//! Implemented formats:
//!
//! - [`raw`]: unstructured `RAW`/`IMG` images via [`RawImage`].
//! - [`vhd`]: fixed Virtual Hard Disk images via [`VhdImage`].
//!
//! Planned formats:
//!
//! - `iso`: ISO 9660 optical images;
//! - `udf`: Universal Disk Format;
//! - `wim`: Windows Imaging Format;
//! - `esd`: solid-compressed WIM variant;
//! - `vhdx`: Virtual Hard Disk v2;
//! - `qcow2`: QEMU copy-on-write v2.

pub mod raw;
pub mod vhd;

pub use raw::RawImage;
pub use vhd::{DynamicVhdHeader, VhdFooter, VhdImage, VhdKind};
