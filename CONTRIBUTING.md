# Contributing to Diskop

Thanks for your interest in Diskop - a Pure Rust library for disk-image
detection, inspection, reading, partition discovery, and image creation.
Contributions of code, tests, fixtures, documentation, and format research are
welcome.

## Before you start

- Read the [project Wiki](https://github.com/scorpionlegend/diskop/wiki),
  especially [Architecture](https://github.com/scorpionlegend/diskop/wiki/Architecture),
  [Roadmap](https://github.com/scorpionlegend/diskop/wiki/Roadmap),
  [Dependency Policy](https://github.com/scorpionlegend/diskop/wiki/Dependency-Policy),
  and [Testing Strategy](https://github.com/scorpionlegend/diskop/wiki/Testing-Strategy).
- Check the roadmap and existing issues before starting.
- For changes that affect architecture, the Pure Rust requirement, dependency
  policy, or long-term compatibility, open an issue and wait for agreement
  before implementing.
- By contributing, you agree that your contribution is licensed under the
  project's MIT License.

## Requirements

- Rust 1.85 or newer (edition 2024). Stable is recommended.
- `cargo`, `rustfmt`, and `clippy`.
- No C or C++ toolchain is required - or accepted - for library
  functionality.

## Setup

```sh
git clone https://github.com/scorpionlegend/diskop.git
cd diskop
cargo build
cargo test
```

Before opening a pull request:

```sh
cargo fmt --all
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features --all-targets
cargo test --doc --all-features
```

## Coding standards

- Write idiomatic Rust for edition 2024.
- `unsafe` is forbidden. Do not add it or depend on a crate that requires it
  without review.
- Never panic on untrusted input. Avoid `unwrap` and `expect` on parsed data;
  return contextual errors.
- Use checked arithmetic (`checked_add`, `checked_mul`, `try_from`) for
  anything derived from an image.
- Validate offsets and lengths against the real source length before use.
- Never allocate directly from an untrusted length field. Enforce `Limits`.
- Keep modules independent: a container implementation must not depend on
  another container.
- Prefer clear, direct code over speculative abstractions.
- Keep platform-specific code isolated in `io` or a dedicated platform shim.

## Formatting

- Run `cargo fmt --all`. CI enforces `cargo fmt --all -- --check`.
- Use the default rustfmt configuration (100-column width, 4-space indent).
- Do not reformat unrelated code in the same pull request.

## Documentation

- Every public item needs a rustdoc comment. Modules use `//!` docs.
- Document *why* for non-obvious parsing decisions, not just *what*.
- Include examples when they clarify usage; doc tests must pass.
- Update the Wiki for design, format, or roadmap changes.
- Update the [Changelog](https://github.com/scorpionlegend/diskop/wiki/Changelog)
  for user-visible changes.
- CI builds docs with warnings denied.

## Testing

- Add tests for every new parser or behavior.
- Cover valid, malformed, and boundary inputs - not just the happy path.
- New parsers need malformed-image tests before they are considered done.
- Add a regression test for every bug fix.
- Do not silently skip tests. Missing fixtures must fail with a clear message;
  `#[ignore]` requires a linked issue and a reason.
- Use synthetic fixtures whenever possible. Real fixtures must be
  license-compatible and documented in `testdata/README.md`.
- Never commit proprietary Windows installation media.
- Add or update a fuzz target for any parser entry point.
- Verify source images are unmodified after reads.
- See the [Testing Strategy](https://github.com/scorpionlegend/diskop/wiki/Testing-Strategy)
  for details.

## Dependency approval

New dependencies are a design decision:

1. Open a separate pull request (or a clearly justified section of an existing
   one) with the audit described in the
   [Dependency Policy](https://github.com/scorpionlegend/diskop/wiki/Dependency-Policy).
2. Confirm the license, absence of native code and build-script surprises,
   `unsafe` usage, platform support, maintenance status, and transitive tree.
3. Prefer disabling default features.
4. Dev-dependencies follow the same policy, with fuzzing/benchmark tooling
   reviewed separately.

A dependency without an audit will not be merged.

## Pull requests

- One logical change per pull request; smaller is better.
- Branch from `main` and keep the branch up to date.
- Fill in the pull request template: motivation, design, testing, and
  checklist.
- Link the issue and roadmap item.
- CI must be green on Windows, Linux, and macOS.
- Update the roadmap checkboxes in the Wiki only when a task is actually done.
- Do not include build outputs, generated files, or large binary fixtures.
- Maintainers review and squash-merge.

## Commit conventions

Diskop uses [Conventional Commits](https://www.conventionalcommits.org/):

```text
<type>(<scope>): <summary>

<body explaining why>

<footer>
```

Types: `feat`, `fix`, `docs`, `refactor`, `test`, `chore`, `ci`, `perf`.
Scopes match modules (`io`, `partition`, `containers::vhd`, `wiki`) or are
omitted. Breaking changes use `!` and a `BREAKING CHANGE:` footer.

Examples:

```text
feat(io): add file-backed ReadAt source
fix(partition): reject GPT entry arrays past the source length
docs(wiki): publish phase 2 roadmap details
```

## Review checklist

- [ ] Bounds and overflow checks are present and tested.
- [ ] Allocations are limited.
- [ ] No panics on untrusted input.
- [ ] Errors carry context.
- [ ] Public API is documented.
- [ ] Tests cover valid, malformed, and boundary cases.
- [ ] No new dependency without an audit.
- [ ] Docs, Wiki, roadmap, and changelog are updated where needed.

## Security

Do not report vulnerabilities in public issues. See
[`SECURITY.md`](SECURITY.md).

## Questions

Open an issue for design questions or a bug report. Be respectful and assume
good faith.
