# Security Policy

## Supported versions

Diskop is pre-1.0 and has no published release yet. Security fixes will target
the latest release and the `main` branch. Once releases exist, this section
will list the supported versions.

## Reporting a vulnerability

**Do not open a public issue containing exploit details.**

Use GitHub's private vulnerability reporting: open the repository's
**Security** tab and choose **Report a vulnerability**. If private reporting is
unavailable, open a minimal public issue asking for a private channel -
without technical details - and a maintainer will follow up.

Please include:

- the affected version or commit;
- a minimal reproducer (a crafted image or the code that builds it);
- the observed impact (panic, out-of-memory, hang, out-of-bounds read, path
  traversal, ...);
- the platform and Rust version;
- any suggested fix.

Maintainers acknowledge reports as soon as practical and coordinate a fix and
disclosure with the reporter.

## Scope

In scope: parsing untrusted disk images through the library API, including
panics, unbounded resource use, out-of-bounds access, and unintended host file
access.

Out of scope: the GitHub repository's infrastructure, vulnerabilities in
third-party dependencies (report them upstream as well), attacks that require
physical access, and issues in applications built with Diskop.

## Security model

Diskop treats every image as hostile input. It forbids `unsafe`, bounds every
allocation and recursion, validates offsets and lengths, and never writes to
source images. Backing images are opened only through a caller-provided
resolver. See the
[Safety and Security](https://github.com/scorpionlegend/diskop/wiki/Safety-and-Security)
page for the full threat model.

## Disclosure

Reports are credited unless the reporter prefers otherwise. Fixes and
advisories are published through GitHub Security Advisories.
