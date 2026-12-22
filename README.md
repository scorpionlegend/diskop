# Diskop

A Pure Rust library for disk-image detection, inspection, reading, partition
discovery, and image creation.

[![CI](https://github.com/scorpionlegend/diskop/actions/workflows/ci.yml/badge.svg)](https://github.com/scorpionlegend/diskop/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.85%2B-orange.svg)](https://www.rust-lang.org)

Diskop is a reusable, cross-platform Rust library for identifying,
inspecting, reading, and eventually writing disk-image formats. It is
designed to be embedded in other Rust applications and is not tied to any
particular installer, operating-system customization tool, or user
interface.

## Status

**Early development.** The project structure, documentation, and roadmap are
established. No image formats are implemented yet; development proceeds in
phases described in the [roadmap](https://github.com/scorpionlegend/diskop/wiki/Roadmap).

## Planned format support

| Format | Kind | Status |
| --- | --- | --- |
| RAW / IMG | Unstructured image | Planned |
| VHD | Virtual disk | Planned |
| VHDX | Virtual disk | Planned |
| QCOW2 | Virtual disk | Planned |
| ISO 9660 | Optical filesystem image | Planned |
| UDF | Optical filesystem image | Planned |
| WIM | Windows imaging format | Planned |
| ESD | Compressed WIM variant | Investigational |

Format support is added incrementally. See
[Supported Formats](https://github.com/scorpionlegend/diskop/wiki/Supported-Formats)
for details and known limitations.

## Design principles

- **Pure Rust** - no C or C++ libraries and no reliance on external
  command-line tools for library functionality.
- **Safe by default** - the crate forbids `unsafe` code and treats every image
  as untrusted input.
- **Bounded resources** - streaming access and configurable limits; images
  are never loaded wholesale into memory.
- **Read-only first** - reading and inspection never modify source images.
- **Explicit failure** - malformed or unsupported images produce contextual
  errors instead of panics or guesses.
- **Cross-platform** - Windows, Linux, and macOS are first-class targets.

## Architecture

Diskop is organized around a small set of layered modules:

```text
diskop
├── io          Random-access byte sources (ReadAt) and adapters
├── detect      Image format identification
├── image       Common image interfaces and metadata
├── block       Virtual block-device access
├── partition   MBR, EBR, and GPT parsing
├── volume      Volume discovery and enumeration
├── containers  Format-specific implementations (RAW, ISO, UDF, WIM, ...)
├── error       Shared error types
└── limits      Configurable resource limits
```

The public API is intentionally independent of internal implementation
dependencies. See [Architecture](https://github.com/scorpionlegend/diskop/wiki/Architecture)
for the design rationale.

## Getting started

Requirements: Rust 1.85 or newer (edition 2024).

```sh
git clone https://github.com/scorpionlegend/diskop.git
cd diskop
cargo build
cargo test
```

## Documentation

Technical documentation and development planning live in the
[project Wiki](https://github.com/scorpionlegend/diskop/wiki):

- [Overview](https://github.com/scorpionlegend/diskop/wiki/Overview)
- [Architecture](https://github.com/scorpionlegend/diskop/wiki/Architecture)
- [Roadmap](https://github.com/scorpionlegend/diskop/wiki/Roadmap)
- [Contributing](CONTRIBUTING.md)

## Contributing

Contributions are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md)
before opening a pull request.

## License

Licensed under the [MIT License](LICENSE).
