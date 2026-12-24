//! Synthetic MBR, EBR, and GPT partition-table tests.

mod common;

use common::{ebr_fixture, gpt_fixture, mbr_fixture};
use diskop::containers::RawImage;
use diskop::limits::Limits;
use diskop::partition::{Mbr, PartitionScheme, ebr, gpt::GptHeader};

#[test]
fn synthetic_mbr_fixture_parses_primary_partition() {
    let data = mbr_fixture().into_vec();
    let source: &[u8] = &data;
    let mbr = Mbr::parse(&source).unwrap();

    assert_eq!(mbr.partitions().len(), 1);
    assert_eq!(mbr.partitions()[0].index, 1);
    assert_eq!(mbr.partitions()[0].start_lba, 2048);
    assert_eq!(mbr.partitions()[0].sector_count, 4096);
    assert_eq!(mbr.partitions()[0].scheme, PartitionScheme::Mbr);
}

#[test]
fn synthetic_ebr_fixture_follows_linked_chain() {
    let data = ebr_fixture().into_vec();
    let device = RawImage::new(data.as_slice());

    let mbr = Mbr::parse(&device).unwrap();
    let extended = mbr
        .partitions()
        .iter()
        .find(|partition| partition.sector_count == 7);
    assert!(extended.is_some());

    let partitions = ebr::parse_chain(&device, extended.unwrap(), &Limits::default()).unwrap();
    assert_eq!(partitions.len(), 2);
    assert_eq!(partitions[0].index, 5);
    assert_eq!(partitions[0].start_lba, 2);
    assert_eq!(partitions[1].index, 6);
    assert_eq!(partitions[1].start_lba, 4);
}

#[test]
fn synthetic_gpt_fixture_parses_header_and_entry() {
    let data = gpt_fixture().into_vec();
    let device = RawImage::new(data.as_slice());

    let header = GptHeader::parse(&device, 1, &Limits::default()).unwrap();
    assert_eq!(header.revision, 0x0001_0000);
    assert_eq!(header.current_lba, 1);
    assert_eq!(header.alternate_lba, 3);
    assert_eq!(header.entry_array_lba, 2);
    assert_eq!(header.entry_count, 4);

    let entries = header.parse_entries(&device, &Limits::default()).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].scheme, PartitionScheme::Gpt);
    assert_eq!(entries[0].index, 1);
    assert_eq!(entries[0].start_lba, 34);
    assert_eq!(entries[0].sector_count, 10);
    assert_eq!(entries[0].name.as_deref(), Some("Data"));
}

#[test]
fn malformed_mbr_is_rejected() {
    let mut data = mbr_fixture().into_vec();
    data[510] = 0;
    data[511] = 0;
    let source: &[u8] = &data;
    assert!(Mbr::parse(&source).is_err());
}

#[test]
fn truncated_gpt_entries_are_rejected() {
    let mut data = gpt_fixture().into_vec();
    data.truncate(1024 + 128);
    let device = RawImage::new(data.as_slice());

    let header = GptHeader::parse(&device, 1, &Limits::default()).unwrap();
    assert!(header.parse_entries(&device, &Limits::default()).is_err());
}

#[test]
fn corrupt_gpt_entry_crc_is_rejected() {
    let mut data = gpt_fixture().into_vec();
    data[1024] ^= 0xFF;
    let device = RawImage::new(data.as_slice());

    let header = GptHeader::parse(&device, 1, &Limits::default()).unwrap();
    assert!(header.parse_entries(&device, &Limits::default()).is_err());
}

#[test]
fn corrupted_ebr_signature_is_rejected() {
    let mut data = ebr_fixture().into_vec();
    data[512 + 510] = 0;
    data[512 + 511] = 0;
    let device = RawImage::new(data.as_slice());

    let mbr = Mbr::parse(&device).unwrap();
    let extended = mbr
        .partitions()
        .iter()
        .find(|partition| partition.sector_count == 7)
        .unwrap();
    assert!(ebr::parse_chain(&device, extended, &Limits::default()).is_err());
}
