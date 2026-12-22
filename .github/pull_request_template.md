## Summary

<!-- What does this change and why? -->

## Related issue / roadmap

<!-- Link the issue and the roadmap item, e.g. "Closes #12, Roadmap Phase 2". -->

## Type of change

- [ ] Bug fix
- [ ] New feature / format support
- [ ] Refactor
- [ ] Documentation / Wiki
- [ ] CI / tooling
- [ ] Other

## Design notes

<!-- For anything non-trivial: trade-offs, format references, limitations. -->

## Testing

<!-- Commands run and results. Malformed/boundary cases are expected for parsers. -->

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --all-targets --all-features -- -D warnings`
- [ ] `cargo test --all-features --all-targets`
- [ ] `cargo test --doc --all-features`

## Checklist

- [ ] Bounds/overflow checks are present and tested.
- [ ] Allocations are bounded by `Limits`.
- [ ] No panics on untrusted input.
- [ ] Errors carry context.
- [ ] Public API is documented.
- [ ] Valid, malformed, and boundary tests are included.
- [ ] No new dependency without an audit.
- [ ] Wiki/roadmap/changelog updated where needed.
- [ ] Source images are never modified.
