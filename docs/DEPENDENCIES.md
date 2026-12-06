# Dependency allow-list

All pure Rust, no_std, no build scripts that invoke a C/C++ compiler (enforced by deny.toml).

| Crate | Used for | Notes |
|---|---|---|
| spin 0.10 | Mutex for frame allocator | tiny, widely used |
| linked_list_allocator 0.10 | kernel heap | will be replaced by an own slab allocator in M13 |
| font8x8 0.3 | built-in 8x8 bitmap font (used by `libs/gfx`) | data only, no code |

Planned (each needs an issue and review): aarch64-cpu, bitflags, fdt, RustCrypto (argon2, sha2, chacha20poly1305, subtle, zeroize), rand_chacha, smoltcp, fontdue.
Own implementations: MMU/page tables, frame allocator, GUI toolkit, IPC, filesystem.
Rejected: any -sys crate, bindgen, libc, OpenSSL, C allocators.

## Supply-chain tooling

| Tool | Where | What it gates |
|---|---|---|
| cargo-deny | `deny.toml`, job `check` in `ci.yml` | licenses, bans (no C/C++ build chains), sources, yanked crates |
| cargo-audit | job `audit` in `supply-chain.yml` (also nightly cron) | RUSTSEC advisories for `Cargo.lock` and `fuzz/Cargo.lock`; warnings (unmaintained, unsound) fail the job |
| cargo-vet | `supply-chain/`, job `vet` in `supply-chain.yml` | every third-party crate is audited, covered by an imported audit (Google, Mozilla, Bytecode Alliance, Embark, ISRG) or exempted. Exemptions are limited to the six crates the kernel links: spin, lock_api, scopeguard, spinning_top, linked_list_allocator, font8x8. Adding a dependency requires `cargo vet` to pass, i.e. an audit or a reviewed exemption. |
| cargo-fuzz | `fuzz/`, job `fuzz` in `fuzz.yml` | targets `elf` (`elf::parse`), `fdt` (`Fdt::parse` plus accessors), `fsh` (`fsh::parse::parse`); each is built and fuzzed for 30 s per run on nightly |
| corpus replay | `libs/{elf,fdt,fsh}/tests/corpus.rs` | the seed corpus in `fuzz/corpus/<target>` runs through the same entry points on stable in `cargo hosttest`; `ok-*` seeds must parse, `err-*` seeds must be rejected |
| miri | planned | |

`fuzz/` is developer tooling, not part of the OS. `libfuzzer-sys` compiles LLVM libFuzzer with a C++ toolchain and needs nightly, so `fuzz/` is its own workspace and is explicitly excluded from the cargo-deny checks (see the comment in `deny.toml`). Nothing in it is linked into a kernel or userland image. Add a minimised, reviewed crashing input to `fuzz/corpus/<target>/` as an `err-*` or `ok-*` seed when a fuzz run finds a bug and the fix lands.
