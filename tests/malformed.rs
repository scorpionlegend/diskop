//! Deterministic malformed-input corpus.
//!
//! Every input is fed through detection, RAW byte reads, block reads, and
//! sub-range views. Any panic fails the test. The corpus combines
//! truncations, bit flips, extreme offsets, and deterministic pseudo-random
//! bytes so regressions are reproducible without external fixtures.

mod common;

use common::{
    Fixture, hybrid_iso_udf_signature, iso9660_signature, qcow2_signature, udf_signature,
    vhd_footer_signature, vhdx_signature, wim_signature,
};
use diskop::block::BlockDevice;
use diskop::containers::RawImage;
use diskop::detect::detect;
use diskop::io::{ReadAt, SubRange};

fn exercise(data: &[u8]) {
    let _ = detect(&data);

    let raw = RawImage::new(data);

    let mut buf = [0_u8; 64];
    let _ = raw.read_at(0, &mut buf);
    let _ = raw.read_exact_at(0, &mut buf);

    let mut block = [0_u8; 512];
    let _ = raw.read_block(0, &mut block);
    let _ = raw.read_block(1, &mut block);

    if let Ok(raw_4k) = RawImage::with_block_size(data, 4096) {
        let mut block = [0_u8; 4096];
        let _ = raw_4k.read_block(0, &mut block);
    }

    for offset in [0, 1, 511, 512, 0x8000, 0x8001, u64::MAX] {
        let _ = raw.read_at(offset, &mut buf);
        let _ = raw.read_exact_at(offset, &mut buf);
    }

    for (start, len) in [(0, 0), (0, 1), (0, u64::MAX), (1, 512), (u64::MAX, 0)] {
        if let Ok(window) = SubRange::new(data, start, len) {
            let mut small = [0_u8; 16];
            let _ = window.read_at(0, &mut small);
            let _ = window.read_exact_at(0, &mut small);
            let _ = window.read_at(u64::MAX, &mut small);
        }
    }
}

fn seeds() -> Vec<Vec<u8>> {
    vec![
        wim_signature().into_vec(),
        vhdx_signature().into_vec(),
        qcow2_signature().into_vec(),
        vhd_footer_signature(1024).into_vec(),
        iso9660_signature().into_vec(),
        udf_signature(1).into_vec(),
        hybrid_iso_udf_signature().into_vec(),
    ]
}

fn corpus() -> Vec<Vec<u8>> {
    let mut inputs = Vec::new();

    for len in [
        0, 1, 2, 7, 8, 15, 16, 511, 512, 513, 1024, 0x8000, 0x8001, 0x8801, 0x9001, 0xA001,
    ] {
        inputs.push(vec![0; len]);
        inputs.push(vec![0xFF; len]);
    }

    for seed in seeds() {
        inputs.push(seed.clone());

        for cut in [
            0,
            1,
            seed.len() / 2,
            seed.len().saturating_sub(1),
            seed.len(),
        ] {
            inputs.push(seed[..cut].to_vec());
        }

        for index in [
            0,
            1,
            7,
            8,
            511,
            512,
            0x8000,
            0x8001,
            seed.len().saturating_sub(1),
        ] {
            if index < seed.len() {
                let mut mutated = seed.clone();
                mutated[index] ^= 0xFF;
                inputs.push(mutated);
            }
        }
    }

    for len in [1, 16, 512, 4096] {
        for seed in 1..=64 {
            inputs.push(Fixture::pseudo_random(len, seed).into_vec());
        }
    }

    inputs
}

#[test]
#[allow(clippy::assert_is_empty)] // the corpus must not be empty
fn malformed_corpus_does_not_panic() {
    let inputs = corpus();
    assert!(!inputs.is_empty());

    for input in &inputs {
        exercise(input);
    }
}
