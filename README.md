# Ferrite OS

A from-scratch, memory-safe operating system written in Rust for aarch64 (QEMU `virt`). Microkernel-style design: the kernel owns memory,
scheduling, IPC and capabilities; the file service, login, shell, networking logic and window manager are separate, host-tested `no_std` libraries
wrapped by thin programs. Every claim in this file is backed by a test named below; what is missing is listed under [Status](#status) and in
[docs/ROADMAP.md](docs/ROADMAP.md).

## Quick start

Requirements: a Rust toolchain (pinned by `rust-toolchain.toml`) and `qemu-system-aarch64`. On Apple Silicon QEMU uses the TCG emulator for the
kernel tests; nothing else is needed.

| What | Command | What it proves |
|---|---|---|
| Host unit tests of all `no_std` libraries | `cargo hosttest` | parsers, filesystem, crypto-free logic, network stack, compositor, permissions |
| Full headless boot test | `sh scripts/ktest.sh` | boots the kernel in QEMU and checks 100+ output lines: MMU audit, scheduler, IPC, file service, shell session, **scripted login**, virtio-blk, virtio-net (DHCP + ping), compositor checksum |
| Same, without devices | `KTEST_NO_DISK=1 sh scripts/ktest.sh`, `KTEST_NO_NET=1 sh scripts/ktest.sh`, `KTEST_NO_RNG=1 sh scripts/ktest.sh` | the explicit "device missing" paths (without virtio-rng TCP fails closed) |
| Kernel fault tests | `sh scripts/fault-tests.sh` | W^X violation, kernel stack overflow (thread and boot stack), heap exhaustion each end in the expected diagnostic |
| Desktop in a window | `cargo krun` | virtio-gpu desktop with anti-aliased fonts, mouse and keyboard, dock, damage-region repaint, Terminal running the EL0 `sh`, Files, Text Editor, Calculator, Settings |
| Build only | `cargo kbuild` | |

Heavy commands are best run one at a time; the boot test takes about a minute after the first build.

### Trying the login and shell by hand
`ferrite.login=1` (QEMU `-append`) starts the text login on the serial console; the first-boot installer creates `/etc/passwd`, `/etc/group`
and `/etc/shadow`. With a virtio-blk disk the file service keeps its tree there (a blank disk is formatted on first boot, the installer runs once); without one it is in memory and the accounts are recreated at every boot.

**Development accounts (public, development only; fixed salts because there is no entropy source yet):**

| user | password | uid:gid |
|---|---|---|
| root | `ferrite` | 0:0 |
| alice | `wonderland` | 1000:100 |
| bob | `builder` | 1001:100 |
| authd | none | 50:50 (service account) |

Passwords use Argon2id (4 MiB, 2 passes; below the 19 MiB recommendation because a user image window is 8 MiB). The 4th wrong attempt locks the
name for 3 s, then 6 s, 12 s, ...

## Status

Working and tested:
- **Boot and memory:** higher-half kernel (TTBR1), W^X, no identity map, per-page audit at boot, frame allocator, heap, kernel stack guard pages.
- **Processes:** EL0 programs from ELF, preemptive round-robin scheduler, kill, wait, timeouts, supervisor (`init`) with readiness and restart backoff.
- **IPC and capabilities:** endpoints, badges, rights that only shrink, shared memory, bounded tables, leak checks at the end of the boot test.
- **File service:** `vfsd` with sessions per badge, bounded handle tables, access modes, shared-buffer transfers, permissions checked per path component.
- **Users:** `authd` (Argon2id verified against RFC 9106 vectors), lockout, `login`, `sh`, uid/gid permission checks.
- **Storage:** `ffs` (checksummed, journaled, fsck-checked; crash-tested at every write) and a virtio-blk driver, as libraries; not yet mounted by `vfsd`.
- **Network:** virtio-net, ARP, IPv4, ICMP, UDP, DHCP, DNS, TCP (NewReno, window scaling, RFC 5961, randomised ISNs from virtio-rng) with capability-style sockets, loopback, and the `nc`, `wget` (http, and https with an explicit `--pin`, `--ca-ed25519` or `--insecure`) and `host` tools (host-tested, boot-tested against QEMU user networking). No UDP sockets, IPv6 or SACK; TLS 1.3 client only, Ed25519 certificates only.
- **Network:** virtio-net, ARP, IPv4, ICMP, UDP, DHCP, DNS (host-tested, boot-tested against QEMU user networking). No TCP or sockets yet.
- **GUI:** the compositor and widget toolkit exist as host-tested libraries and render a checksummed scene headlessly. The on-screen desktop (`libs/deskui`, host-tested, anti-aliased fonts, native 2x rendering)
  boots to a graphical login (development accounts below, Argon2id, lockout, Shut down / Restart), then shows the session user in the top bar with a clock (RTC), power (QEMU: AC only), network and
  volume (no audio device: shown as such) tray, quick settings, minimise to the dock, Alt-Tab, and lock / log out. The Terminal runs the EL0 `sh` on pipes as the signed-in user (identity bound at the file service by the session daemon `deskd`), and Files, Text Editor, Calculator and Settings work on the same file service.
  Limits: the compositor and the desktop are not connected (the desktop is drawn by the kernel); the apps have no rename, copy or selection, and their settings are not saved; no audio driver, no battery on QEMU, no password change; power buttons use PSCI and are untested.

Not done (see the roadmap for the plan): persistent root filesystem, TLS, per-CPU run queues and priority inheritance for the SMP scheduler, graphical session on the new compositor and apps, memory
quotas, KASLR/PAC/BTI, CI matrix with fuzzing and Miri. Multi-CPU: the kernel starts the CPUs the device tree lists (PSCI) and schedules on all of them from one locked queue with three priority classes (docs/SMP.md); the classes are weak by design (short aging) and have no host-independent test of their effect.

## Layout
`kernel/` kernel; `libs/` host-testable `no_std` crates (vfs, ffs, fsproto, fsserver, authd, perm, manifest, net, wm, widget, gfx, kvm, elf, fdt, ...);
`userland/` separate workspace of EL0 programs (vfsd, sh, login, installer, authd, ping, ...); `scripts/` boot and fault tests; `docs/` roadmap,
architecture, dependency policy; `fuzz/` cargo-fuzz targets.

## Contributing and quality rules
No unexplained fallbacks: errors are explicit and parsers strict. Every `unsafe` block has a `SAFETY` comment. Logic that can be tested on the
host lives in `forbid(unsafe_code)` crates with edge-case tests. Dependencies are vetted by `cargo-deny` and `cargo-vet` (`docs/DEPENDENCIES.md`).

## License
BSD 3-Clause, see [LICENSE](LICENSE).
