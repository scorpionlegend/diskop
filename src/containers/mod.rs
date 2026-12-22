//! Format-specific disk-image implementations.
//!
//! Each container implements the common interfaces from [`crate::image`] and
//! exposes only the capabilities its format genuinely supports.
//!
//! Planned formats:
//!
//! - `raw`: unstructured images;
//! - `iso`: ISO 9660 optical images;
//! - `udf`: Universal Disk Format;
//! - `wim`: Windows Imaging Format;
//! - `esd`: solid-compressed WIM variant;
//! - `vhd`: Virtual Hard Disk;
//! - `vhdx`: Virtual Hard Disk v2;
//! - `qcow2`: QEMU copy-on-write v2.
