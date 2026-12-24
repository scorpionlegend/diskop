//! Volume discovery and enumeration.
//!
//! A volume is a usable region of a disk image described by a partition table
//! or container metadata. This module describes the region only: it does not
//! parse a filesystem or mount it.

use std::ops::Range;

use crate::partition::{Partition, PartitionScheme};

/// The source of a volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum VolumeSource {
    /// A partition entry in an MBR or GPT table.
    Partition,
    /// The whole disk, used when no partition table is known.
    WholeDisk,
}

/// A shared volume model.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Volume {
    /// One-based volume index in discovery order.
    pub index: u32,
    /// Source table or scheme that defined this volume.
    pub source: VolumeSource,
    /// Partitioning scheme, when the volume came from a partition table.
    pub scheme: Option<PartitionScheme>,
    /// Partition-table entry number, when applicable.
    pub partition_index: Option<u32>,
    /// Logical sector size used for the extent.
    pub sector_size: u32,
    /// Absolute byte range of the volume.
    pub byte_range: Range<u64>,
    /// Optional scheme-specific partition name.
    pub name: Option<String>,
}

impl Volume {
    /// Creates a volume backed by a partition entry.
    ///
    /// Returns `None` if the sector size is zero or the partition range
    /// overflows `u64`.
    #[must_use]
    pub fn from_partition(index: u32, partition: &Partition, sector_size: u32) -> Option<Self> {
        let byte_range = partition.byte_range(sector_size)?;
        Some(Self {
            index,
            source: VolumeSource::Partition,
            scheme: Some(partition.scheme),
            partition_index: Some(partition.index),
            sector_size,
            byte_range,
            name: partition.name.clone(),
        })
    }

    /// Creates a whole-disk volume.
    #[must_use]
    pub fn whole_disk(index: u32, size: u64, sector_size: u32) -> Option<Self> {
        if sector_size == 0 {
            return None;
        }
        Some(Self {
            index,
            source: VolumeSource::WholeDisk,
            scheme: None,
            partition_index: None,
            sector_size,
            byte_range: 0..size,
            name: None,
        })
    }
}

/// Enumerates volumes from a partition list.
///
/// Empty or zero-sector partitions are omitted. Volumes are numbered in
/// partition discovery order, starting at 1.
#[must_use]
pub fn from_partitions(partitions: &[Partition], sector_size: u32) -> Vec<Volume> {
    if sector_size == 0 {
        return Vec::new();
    }
    let mut volumes = Vec::new();
    for partition in partitions {
        if partition.sector_count == 0 {
            continue;
        }
        let Some(index) = u32::try_from(volumes.len())
            .ok()
            .and_then(|n| n.checked_add(1))
        else {
            break;
        };
        if let Some(volume) = Volume::from_partition(index, partition, sector_size) {
            volumes.push(volume);
        }
    }
    volumes
}

#[cfg(test)]
mod tests {
    use super::{Volume, VolumeSource, from_partitions};
    use crate::partition::{Guid, Partition, PartitionScheme, PartitionType};

    fn mbr_partition(index: u32, start: u64, count: u64) -> Partition {
        Partition {
            scheme: PartitionScheme::Mbr,
            index,
            start_lba: start,
            sector_count: count,
            type_id: PartitionType::Mbr(0x83),
            name: None,
            unique_id: None,
            attributes: 0,
            flags: 0,
        }
    }

    fn gpt_partition(index: u32, start: u64, count: u64) -> Partition {
        Partition {
            scheme: PartitionScheme::Gpt,
            index,
            start_lba: start,
            sector_count: count,
            type_id: PartitionType::Gpt(Guid::from_bytes([1; 16])),
            name: Some("Data".to_owned()),
            unique_id: Some(Guid::from_bytes([2; 16])),
            attributes: 0,
            flags: 0,
        }
    }

    #[test]
    fn enumerates_mbr_and_gpt_volumes() {
        let partitions = vec![mbr_partition(1, 2048, 4096), gpt_partition(2, 8192, 2048)];
        let volumes = from_partitions(&partitions, 512);

        assert_eq!(volumes.len(), 2);
        assert_eq!(volumes[0].index, 1);
        assert_eq!(volumes[0].partition_index, Some(1));
        assert_eq!(volumes[0].scheme, Some(PartitionScheme::Mbr));
        assert_eq!(volumes[0].source, VolumeSource::Partition);
        assert_eq!(volumes[0].byte_range, 1_048_576..3_145_728);
        assert_eq!(volumes[1].partition_index, Some(2));
        assert_eq!(volumes[1].scheme, Some(PartitionScheme::Gpt));
        assert_eq!(volumes[1].name.as_deref(), Some("Data"));
    }

    #[test]
    fn skips_zero_sector_partitions() {
        let partitions = vec![mbr_partition(1, 0, 0), mbr_partition(2, 1, 10)];
        let volumes = from_partitions(&partitions, 512);
        assert_eq!(volumes.len(), 1);
        assert_eq!(volumes[0].partition_index, Some(2));
    }

    #[test]
    fn whole_disk_volume_is_supported() {
        let volume = Volume::whole_disk(1, 8192, 512).unwrap();
        assert_eq!(volume.source, VolumeSource::WholeDisk);
        assert_eq!(volume.scheme, None);
        assert_eq!(volume.byte_range, 0..8192);
    }

    #[test]
    #[allow(clippy::assert_is_empty)] // emptiness is the assertion
    fn zero_sector_size_is_rejected() {
        assert_eq!(Volume::whole_disk(1, 8192, 0), None);
        assert!(from_partitions(&[mbr_partition(1, 1, 10)], 0).is_empty());
    }

    #[test]
    fn volume_rejects_overflowing_partition_range() {
        let partition = Partition {
            start_lba: u64::MAX,
            sector_count: 2,
            ..mbr_partition(1, 0, 0)
        };
        assert!(Volume::from_partition(1, &partition, 512).is_none());
    }
}
