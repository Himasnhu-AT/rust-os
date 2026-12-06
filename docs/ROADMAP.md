# Ferrite OS Roadmap

Memory-safe hobby OS in 100% Rust. Target: aarch64 on QEMU `virt` (HVF-accelerated on Apple Silicon). Microkernel-style: kernel does memory, scheduling, IPC and capabilities; drivers, filesystem, network and GUI are unprivileged userspace servers.

Each milestone is a GitHub milestone; each task is an issue with acceptance criteria.

| # | Milestone | Done when |
|---|---|---|
| M0 | Foundations | repo, CI, docs, issue templates, `cargo krun` works |
| M1 | Boot & console | QEMU prints "Hello Ferrite" and exits 0 (**done**) |
| M2 | Memory | frame allocator, page tables, W^X, heap; write to RO page faults cleanly (**done**) |
| M3 | Traps & time | exception vectors, GICv3, 100 Hz timer IRQ, wfi idle, fault backtrace (**done**) |
| M4 | Processes & scheduling | EL0 user programs, address spaces, ELF loader, syscalls, preemption |
| M5 | IPC & capabilities | message passing, shared memory, handle table, init spawns servers |
| M6 | Storage & filesystem | virtio-blk, own checksummed journaling FS, VFS server, fuzzed |
| M7 | Shell & core utils | libos, shell, ls/cat/cp/mv/rm/mkdir/ps/kill, pipes |
| M8 | Users & login | authd (Argon2id), users/groups, permissions, login/session |
| M9 | Graphics & input | virtio-gpu, virtio-input, gfx crate, font rendering |
| M10 | GUI / window manager | compositor, window protocol, widgets, graphical login |
| M11 | System apps | terminal, files, editor, settings, system monitor, calculator |
| M12 | Networking | virtio-net, smoltcp, DHCP/DNS, sockets, ping/curl-like tool |
| M13 | Hardening & release | ASLR, PAC/BTI, fuzzing, Miri, SMP, v0.1 image |

Stretch: x86_64 port, USB, audio, package manager, WASM app sandbox, Raspberry Pi boot.

## Security principles
- `unsafe` only in small documented modules; `unsafe_op_in_unsafe_fn` denied; SAFETY comments required (clippy `undocumented_unsafe_blocks`).
- W^X, per-process address spaces, guard pages, capability handles (no ambient authority), validated user pointers.
- Parsers (FS, ELF, network) are `forbid(unsafe_code)` and fuzzed.

## Dependency policy
See DEPENDENCIES.md. Pure-Rust, `no_std`, minimal. No `-sys` crates, no libc, no C/C++ build chains (enforced by `cargo deny`).

## Status notes

- M5 (#12): capability tables, synchronous rendezvous IPC, capability transfer and shared memory are implemented and boot-tested (init spawns an echo server and client). Failure paths are explicit: no silent fallbacks for DTB, GIC, timer or spawn errors.
Completed tasks (closed via PR): #6 frame allocator, #9 exception vectors + fault reporting, #10 GICv3 + timer tick, #19 virtio-input, #20 virtio-gpu.
Partly done (kept open): #3 (identity map with W^X; higher-half still to do), #4 (heap done; guard pages still to do), #14/#18 (shell and utils run in-kernel as the `fsh` crate; userspace port comes with M4/M5), #21 (canvas + font live in the kernel; to be split into a crate).
