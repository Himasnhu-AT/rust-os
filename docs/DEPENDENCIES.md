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
Tooling: cargo-deny, cargo-audit, cargo-vet, cargo-fuzz, miri.
