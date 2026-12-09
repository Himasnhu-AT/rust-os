# Changelog

All notable changes to Ferrite OS. Format: [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The project is pre-1.0: any minor
version may change the syscall ABI, the on-disk format and the manifest format.

## [Unreleased]

### Added
- Release tooling: `scripts/release.sh` builds the kernel image and a blank data disk reproducibly and writes `SHA256SUMS`
  (`--verify` rebuilds from scratch and compares; the build uses a fixed stage directory because cargo hashes absolute paths of out-of-workspace path dependencies into symbols). A tag `v*` runs the release workflow.
- CI: stable toolchain job next to the pinned one, boot-test matrix (debug and release images; with and
  without disk, NIC and entropy device), userland clippy, a reproducibility check, and an unsafe ratchet (`scripts/check-unsafe.sh`).
- `KTEST_PROFILE=release` runs the boot test against the release image.

### Changed
- Release builds keep arithmetic overflow checks (kernel and userland); an overflow is a fail-stop panic, not a silent wrap.

### Known gaps (hardening, see docs/ROADMAP.md M21)
- No stack protector: it needs a nightly compiler for this target. The kernel relies on guard pages (fault-tested) and Rust's bounds checks.
- No KASLR, user ASLR, PAC/BTI, Miri or sanitiser builds yet.

## Version plan for the first beta

The kernel crate is 0.0.3; library crates are 0.1.0 and are not published. To cut `v0.1.0-beta.1`:
1. Land the milestone work intended for the beta and make sure the full CI matrix is green on `main`.
2. Set `version = "0.1.0-beta.1"` in `kernel/Cargo.toml` (the version `scripts/release.sh` stamps on the artifacts) and run `cargo update -w`
   so `Cargo.lock` follows; commit with the changelog section renamed to `[0.1.0-beta.1] - <date>`.
3. Tag the commit `v0.1.0-beta.1` and push the tag. The release workflow refuses a tag that does not match `kernel/Cargo.toml`, rebuilds,
   checks reproducibility and attaches `ferrite-<version>-kernel.bin`, `ferrite-<version>-disk.img` and `SHA256SUMS` to a pre-release.
4. After the tag, start the next cycle: add a fresh `[Unreleased]` section to this file.

Artifacts are not signed yet (no signing key exists; Ed25519 arrives with M18). Verify downloads against `SHA256SUMS`.
