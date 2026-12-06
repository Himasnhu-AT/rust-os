# Dependency allow-list

Currently: **none** (kernel has zero dependencies).

Planned (each needs an issue and review): `aarch64-cpu`, `spin`, `bitflags`, `fdt`, RustCrypto (`argon2`, `sha2`, `chacha20poly1305`, `subtle`, `zeroize`), `rand_chacha`, `smoltcp`, `fontdue`.
Own implementations: allocator, filesystem, GUI toolkit, IPC.
Rejected: any `-sys` crate, bindgen, libc, OpenSSL, C allocators.
Tooling: cargo-deny, cargo-audit, cargo-vet, cargo-fuzz, miri.
