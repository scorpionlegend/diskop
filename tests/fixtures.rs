//! Integration tests for the synthetic fixture builders.

mod common;

use common::{
    Fixture, TempImage, hybrid_iso_udf_signature, iso9660_signature, qcow2_signature,
    udf_signature, vhd_footer_signature, vhdx_signature, wim_signature,
};
use diskop::detect::{Detection, detect};
use diskop::image::ImageFormat;

#[test]
fn writes_values_at_offsets_and_extends() {
    let mut fixture = Fixture::new();
    fixture.write(4, b"abcd");
    fixture.write_u16_le(0, 0x1234);
    fixture.write_u32_be(8, 0xDEAD_BEEF);
    fixture.write_u64_le(12, 0x0102_0304_0506_0708);

    assert_eq!(fixture.len(), 20);
    assert_eq!(&fixture.as_slice()[..2], &[0x34, 0x12][..]);
    assert_eq!(&fixture.as_slice()[4..8], b"abcd");
    assert_eq!(&fixture.as_slice()[8..12], &[0xDE, 0xAD, 0xBE, 0xEF][..]);
    assert_eq!(
        &fixture.as_slice()[12..20],
        &[0x08, 0x07, 0x06, 0x05, 0x04, 0x03, 0x02, 0x01][..]
    );
}

#[test]
fn writes_big_endian_values() {
    let mut fixture = Fixture::zeroed(2);
    fixture.write_u16_be(0, 0x1234);
    assert_eq!(fixture.as_slice(), [0x12, 0x34]);

    let mut fixture = Fixture::zeroed(4);
    fixture.write_u32_le(0, 0x1234_5678);
    assert_eq!(fixture.as_slice(), [0x78, 0x56, 0x34, 0x12]);

    let mut fixture = Fixture::zeroed(8);
    fixture.write_u64_be(0, 0x0102_0304_0506_0708);
    assert_eq!(
        fixture.as_slice(),
        [0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08]
    );
}

#[test]
fn pad_to_only_grows() {
    let mut fixture = Fixture::zeroed(3);
    fixture.pad_to(8);
    assert_eq!(fixture.len(), 8);

    fixture.pad_to(2);
    assert_eq!(fixture.len(), 8);
}

#[test]
fn signature_fixtures_are_detected() {
    assert_eq!(
        detect(&wim_signature().into_vec()).unwrap(),
        Detection::Unique(ImageFormat::Wim)
    );
    assert_eq!(
        detect(&vhdx_signature().into_vec()).unwrap(),
        Detection::Unique(ImageFormat::Vhdx)
    );
    assert_eq!(
        detect(&qcow2_signature().into_vec()).unwrap(),
        Detection::Unique(ImageFormat::Qcow2)
    );
    assert_eq!(
        detect(&iso9660_signature().into_vec()).unwrap(),
        Detection::Unique(ImageFormat::Iso9660)
    );
    assert_eq!(
        detect(&udf_signature(1).into_vec()).unwrap(),
        Detection::Unique(ImageFormat::Udf)
    );
    assert_eq!(
        detect(&vhd_footer_signature(1024).into_vec()).unwrap(),
        Detection::Unique(ImageFormat::Vhd)
    );
}

#[test]
fn hybrid_fixture_is_ambiguous() {
    let data = hybrid_iso_udf_signature().into_vec();
    let Detection::Ambiguous(candidates) = detect(&data).unwrap() else {
        panic!("expected ambiguous detection");
    };
    assert!(candidates.contains(&ImageFormat::Iso9660));
    assert!(candidates.contains(&ImageFormat::Udf));
}

#[test]
fn temp_images_are_unique_and_cleaned_up() {
    let first = TempImage::new(b"first");
    let second = TempImage::new(b"second");
    assert_ne!(first.path(), second.path());

    let path = first.path().to_path_buf();
    assert_eq!(std::fs::read(&path).unwrap(), b"first");
    drop(first);
    assert!(!path.exists());

    assert_eq!(std::fs::read(second.path()).unwrap(), b"second");
}
