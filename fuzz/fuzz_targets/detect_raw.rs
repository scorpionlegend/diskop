#![no_main]

use diskop::block::BlockDevice;
use diskop::containers::RawImage;
use diskop::detect::detect;
use diskop::io::ReadAt;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Detection must never panic; errors and ambiguity are valid outcomes.
    let _ = detect(&data);

    let raw = RawImage::new(data);

    let mut small = [0_u8; 64];
    let _ = raw.read_at(0, &mut small);
    let _ = raw.read_exact_at(0, &mut small);

    let mut block = [0_u8; 512];
    let _ = raw.read_block(0, &mut block);
    let _ = raw.read_block(1, &mut block);

    if let Ok(raw_4k) = RawImage::with_block_size(data, 4096) {
        let mut block = [0_u8; 4096];
        let _ = raw_4k.read_block(0, &mut block);
    }

    // Drive offsets from the input to explore boundary values such as
    // u64::MAX without assuming a minimum input length.
    let offset = data
        .first_chunk::<8>()
        .map_or(0, |bytes| u64::from_le_bytes(*bytes));
    let _ = raw.read_at(offset, &mut small);
    let _ = raw.read_exact_at(offset, &mut small);
});
