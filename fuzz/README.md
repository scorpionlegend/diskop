# Fuzzing

Fuzz targets for Diskop. This directory is a separate Cargo project and is
never linked into the published library.

The fuzz harness uses `libfuzzer-sys`, which builds libFuzzer (C++) through
the `cc` crate. This is development tooling only: it does not affect Diskop's
Pure Rust library requirement, and none of it is compiled into the `diskop`
crate. Its `Cargo.lock` is committed for reproducible fuzzing.

## Requirements

- Nightly Rust
- [`cargo-fuzz`](https://github.com/rust-fuzz/cargo-fuzz)

## Run

```sh
cargo install cargo-fuzz
cargo +nightly fuzz run detect_raw
cargo +nightly fuzz run detect_raw -- -max_total_time=60
```

## Targets

| Target | Covers |
| --- | --- |
| `detect_raw` | Signature detection and RAW byte/block reads, including input-driven offsets |

## Corpus and artifacts

`cargo-fuzz` writes inputs to `corpus/` and crashes to `artifacts/`; both are
ignored by git. Add small seeds to `corpus/detect_raw/` when useful. A crashing
input should become a regression test in the library test suite.

## CI

Fuzzing is not part of the required CI matrix yet. It runs manually or on a
schedule, as described in the
[Testing Strategy](https://github.com/scorpionlegend/diskop/wiki/Testing-Strategy).
