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
| M12 | Networking | virtio-net, own `no_std` stack (no smoltcp), DHCP/DNS, ping tool; TCP, sockets, `nc`/`wget`/`host`: see the M17 table |
| M13 | Hardening & release | ASLR, PAC/BTI, fuzzing, Miri, SMP, v0.1 image |

### Phase 2: from tested parts to a fully functional system (M14-M22)

Phase 1 produced verified building blocks; phase 2 connects them into a system a person can use, and keeps the strict engineering rules (explicit errors, tested edge cases, no silent test skips).

| # | Milestone | Done when | Quality bar |
|---|---|---|---|
| M14 | Persistent system | `vfsd` serves `ffs` over virtio-blk; files survive reboot; power-cut test at VM level; `/etc` persisted, installer runs once | per-block checksums on **file data** too; fsck in CI |
| M15 | SMP scheduler | PSCI bring-up, per-CPU run queues, IPIs, stealing, priority classes with inheritance for IPC servers; tests run at 1 and 4 CPUs | priority classes and inheritance; SMP in the default CI run, not manual |
| M16 | Real desktop | compositor owns virtio-gpu/input; window protocol over IPC with shared-memory surfaces; terminal (EL0 `sh` on a pty), files, editor, settings, monitor, calculator; graphical login | popup/subsurface window types, clipboard with drag and drop, keyboard layout set beyond two, UTF-8 beyond Latin via a fallback font chain |
| M17 | Sockets and TCP | TCP (NewReno, window scaling, reassembly, RFC 5961, randomised ISN), UDP sockets API, `curl`/`nc`/`host` tools, loopback | IPv6 and SACK are in scope. Partly done: TCP, TCP sockets, loopback, `nc`/`wget`/`host`; not done: UDP sockets, IPv6, SACK, per-process socket quota (see the M17 table) |
| M18 | Crypto and secure transport | AES-GCM, ChaCha20-Poly1305, X25519, Ed25519, SHA-2, HKDF, constant-time, Wycheproof/CAVP vectors; TLS 1.3 client and server; entropy from virtio-rng with CSPRNG | TLS server and 1.2 fallback decision documented; **no** hand-rolled ECDSA/RSA verification without differential tests against an independent implementation. Partly done: the primitives (SHA-2, HMAC, HKDF, both AEADs, X25519, Ed25519) in `libs/crypto`; TLS, entropy hookup and the rest are not: see the M18 table |
| M19 | Remote access | SSH server (strict KEX, ed25519, key auth), SFTP; audited against a stock OpenSSH client in CI | passwords and SFTP |
| M20 | Resource control and isolation | per-process memory quota and OOM policy; kernel heap exhaustion returns errors instead of aborting; **no ambient authority**: file access through directory capabilities, service names require a registration capability; futexes across processes | no quota-free processes, no ambient filesystem or service-name authority |
| M21 | Hardening | KASLR, user ASLR, PAC/BTI, stack protector, Miri on host crates, cargo-fuzz targets run in CI for every parser, sanitiser builds | mitigations are measured, not assumed |
| M22 | Release and CI | GitHub Actions matrix (HVF/TCG x debug/release x 1/4 CPUs x direct/UEFI), PASS-marker test protocol, **no silent test skips** (a missing host tool fails the job), reproducible image, signed release, docs for every service | every merge is gated by the full matrix |
| M23 | Sandboxing | every installed app and non-system process runs in a sandbox: signed manifest, launcher (`appd`), per-job quotas, syscall allow-list per class, per-session file root, audit log; design in [SANDBOXING.md](SANDBOXING.md) | adversarial boot test passes in every CI cell; no ambient authority reachable by an app |

Design rules for phase 2:
- user-memory access through unprivileged load/store (LDTR/STTR) with PAN and fault fix-up ranges; generation-tagged handles with rights that cannot grow; atomic handle transfer; IPC memory charged per process with a collector for handle cycles;
- libraries are pure (time, entropy and I/O passed in), so the kernel links exactly the code the host tests run;
- the guest prints machine-readable PASS/FAIL markers and powers off through PSCI so the exit code is the test result; hermetic loopback servers for network and TLS tests; headless pixel/checksum end-to-end tests;
- document invariants and lock order in the code and a limits module in the ABI.

Pitfalls to avoid: ambient filesystem/service authority; no memory quota or OOM policy; kernel paths that abort on allocation failure; no exploit mitigations; tests that silently skip when a host tool is missing; a single-user system without permissions.

Stretch: x86_64 port, USB, audio, package manager, WASM app sandbox (as an inner sandbox, see SANDBOXING.md), Raspberry Pi boot.

## How to use the references

- **OSTEP** (*Operating Systems: Three Easy Pieces*, Arpaci-Dusseau) is the design checklist for the kernel and servers. Chapter numbers below are the chapters to re-read before starting the milestone. A milestone is not closed until each edge case listed for it either has a test or an open issue saying why not.
- **Linux From Scratch** (not OSTEP's log-structured file system, which is also abbreviated LFS) is used only for the userland layer: FHS directory layout, init and service ordering, `/etc/passwd` and `/etc/shadow` conventions, boot scripts. It is not a model for the kernel.
- seL4/L4 papers inform the capability and IPC design (M5), since OSTEP does not cover microkernel IPC.

Test status: **T** = automated test exists (in `scripts/ktest.sh`, host unit tests or CI), **P** = planned, test not written yet. Nothing marked T is claimed without a test that fails when the behaviour breaks.

## Milestone detail and edge-case register

### M2 Memory (done) — OSTEP ch. 13-15, 17-20
| Edge case | Status |
|---|---|
| Double free of a physical frame panics instead of corrupting the allocator | assert exists; no negative test yet (P) |
| Write to a read-only kernel page faults cleanly (EC 0x25) | T (CI fault-test job) |
| Writable+executable mappings are impossible (W^X, WXN) | T (ELF loader rejects W+X; kernel map built without it) |
| Heap exhaustion is an explicit panic ("memory allocation of N bytes failed"), not silent | T (scripts/fault-tests.sh, heap-exhaust-test) |
| Heap fragmentation under mixed sizes | P |
| Guard pages under kernel thread stacks: overflow faults and is reported as "kernel stack overflow in thread N 'name'" on a dedicated exception stack | T (stack-overflow-test; boot-time probe in selftest: kernel stack guard pages) |
| Guard page under the boot stack | T (stack-overflow-test-boot) |
| Thread stack slots exhaust cleanly (spawn fails) and are recycled on reap | T (kstack::selftest) |
| A single stack frame larger than a page can jump over the guard page (no stack probes) | P (known limitation, see mm/kstack.rs) |
| Higher-half kernel (#3): image linked at `0xffffff8040080000` (KBASE + physical), all RAM and devices at KBASE + PA through TTBR1; the identity map exists only for the few instructions between enabling the MMU and the jump, then TTBR0 is the empty root and kernel threads have no low-half mapping | T (`boot_map`/boot.rs; ktest: `selftest: higher-half map OK` audits every live page, `TTBR0 = empty root`, identity aliases of text/RAM/UART probed unmapped with AT) |
| Higher-half map is W^X and exact: text RX, rodata RO, everything else RW+NX, devices nGnRE+NX, nothing EL0-reachable, every leaf at KBASE + PA, nothing past RAM, guard pages unmapped | T (`libs/kvm` host tests build the tables and audit them, and mutate one entry at a time to prove each violation is detected; the same audit runs over the live tables at boot) |
| Address conversion is checked: a physical address outside the 39-bit space, or a non-kernel virtual address passed to `virt_to_phys`, is an error (a panic in the kernel), never silently accepted | T (`libs/kvm` host tests) |
| User root tables share nothing with the kernel (a fresh root is all zero); EL0 reading kernel text at its higher-half address gets a permission fault; the old physical addresses (`0x4000_0000`, UART) are unmapped for EL0 and EL1 | T (ktest: `mm::mmu::selftest`, segv/badread/ptrcheck, ESR DFSC check in ktest.sh) |
| Kernel image larger than the 12 MiB 4 KiB-page window fails at link time | T (linker `ASSERT`; `libs/kvm` layout validation tests for the same bound) |
| Not done for #3: KASLR, PAN/PXN-user hardening beyond EL0-inaccessible kernel pages, RAM size from the device tree (still the built-in 512 MiB, checked against the DTB), a separate read-only mapping granularity for the linear map beyond the image | P |
| TLB: every address-space switch currently runs `tlbi vmalle1`; ASIDs would avoid the flush (ch. 19) | P |

### M3 Traps & time (done) — OSTEP ch. 6 (limited direct execution), ch. 36
| Edge case | Status |
|---|---|
| Timer interrupts arrive at 100 Hz and the CPU sleeps in `wfi` between them | T (timer self-test) |
| Interrupt storm / lost EOI: handler acknowledges and ends every INTID it reads, spurious (1020+) ignored | P (no spurious-interrupt test) |
| Exception from kernel mode reports ESR/ELR/FAR and a backtrace, then halts | T (fault-test) |
| Hardware that never answers (GIC redistributor wake, timer frequency 0) stops boot with a message instead of continuing | P (code asserts; no test can inject the fault yet) |

### M4 Processes & scheduling (done) — OSTEP ch. 4-9, 26, 28
| Edge case | Status |
|---|---|
| User code reading or writing kernel memory is killed, not the kernel | T (badread and segv read the kernel's higher-half text, badwrite writes a read-only user page; ptrcheck passes kernel-half and old identity addresses to write()) |
| Hostile syscall pointers (kernel addresses, wrapping lengths, unmapped, read-only target) are rejected | T (ptrcheck) |
| ELF with overlapping segments, W+X segments, entry outside code, segment outside the user window is rejected | T (elf crate host tests) |
| A process's frames and page tables are returned when it exits or faults | T (free-frame count compared before/after) |
| A thread that never yields cannot starve others (preemption) | T (scheduler self-test) |
| Starvation under a priority scheme; MLFQ priority boost (ch. 8) | P (scheduler is plain round-robin; policy work is a separate issue) |
| Thread limit: spawn beyond `MAX_THREADS` fails with an error | P (limit exists, not exercised) |
| The scheduler always has a runnable target (idle thread) | T (every blocking test depends on it) |
| Kill of a user process while blocked in IPC | T (blocker-recv, blocker-send) |
| Kill of a user process while running or ready (torn down at the next IRQ/syscall return) | T (spin) |
| A process can only kill processes it spawned | P (implemented, no negative test) |
| Kernel threads cannot be killed (a preempted lock holder would deadlock the kernel) | T (kmain kill refused) |
| Fork/exec-style process API (ch. 5): not planned; processes are spawned from a named program with an explicit capability set | n/a (design decision) |

### M5 IPC & capabilities — OSTEP ch. 26, 28, 30-32 (concurrency), seL4/L4
| Edge case | Status |
|---|---|
| No lost wake-up: waiters become Blocked while holding the endpoint lock and re-check their condition after every wake-up (ch. 30) | T (stress test: 4 senders, 200 messages, sum checked) |
| Lock order endpoint -> scheduler is never reversed (ch. 32, deadlock) | T by construction; documented in `ipc.rs`; P for a lockdep-style debug check |
| Every lock reachable from the scheduler or an interrupt is taken with IRQs masked (the frame allocator was not, and deadlocked on slow CI when a process was reaped while `kmain` held it) | fixed; no regression test (P: debug assertion that such locks are only taken masked) |
| Rights only shrink: derived capability cannot gain rights; receive-only handle cannot send | T (echo-client) |
| Bad or closed handle returns an error | T (echo-client) |
| Capability table full: creating a handle fails cleanly; recv refuses to block when a transferred capability would be dropped | T (capfill) |
| Receive buffer smaller than the maximum message is refused, never truncated | T (capfill, echo-client) |
| Killing a process blocked in send or recv leaks no endpoint, no shared memory, no frames | T (live-object counters and frame count after kills) |
| A killed sender's undelivered message is removed from the queue | T (blocker-send) |
| Shared memory freed only when the last mapping and capability are gone; no double free | T (frame double-free assert + live counters) |
| Capability revocation | P |
| IPC timeouts: recv, send and wait take a timeout and return ETIMEDOUT | T (wait and recv timeouts used by init; send timeout P) |
| Priority inversion through a server (ch. 32 / Mars Pathfinder): a low-priority client holding a server blocks a high-priority one | P (needs priorities first) |
| Many-to-one fairness: one flooding sender must not starve the others (FIFO queue) | P |
| init starts services in order, collects exit status with `wait`, restarts a failing service a bounded number of times, then reports it as failed | T (init + crasher: 3 restarts then give up) |
| Exit status distinguishes normal exit, kill (137) and fault (139) | T (segv, spin, svc-late statuses asserted in ktest) |
| Uncollected exit records are bounded (oldest dropped per parent) | P |
| Readiness protocol: a service sends its pid to init's ready endpoint; dependents start only after it, a service that is not ready in time is killed and its dependents skipped | T (svc-ok/svc-dep/svc-late/svc-orphan) |
| Restart backoff (10, 20, 40 ms) without blocking supervision of other services | T (crasher) |
| init survives and keeps supervising when a service floods it with exits | P |

### M6 Storage & filesystem — OSTEP ch. 36-44
| Edge case | Status |
|---|---|
| virtio-blk requests are validated before the device sees them: zero length, length not a multiple of 512, sector range past capacity or overflowing, write to a read-only device, FLUSH without VIRTIO_BLK_F_FLUSH are all errors | T (`libs/blkdev` host tests; kernel self-test checks 7 rejections on the real device) |
| virtio-blk status byte maps to errors (IOERR, UNSUPP, unknown or never-written status are never treated as success) | T (`libs/blkdev` host tests); P for fault injection on a real device |
| Transfers larger than the driver's bounce buffer are chunked correctly; data round-trips, first and last sector included, and the boot self-test restores every sector it touches | T (kernel self-test with a 35 KiB transfer, ktest checks the host image is all zero afterwards) |
| virtio-blk request timeout: the device is marked broken and later requests fail with `DeviceBroken` (its DMA buffer is never reused) | P (code path exists, no test can make QEMU stall) |
| 4096-byte block adapter: block n is sectors 8n..8n+8, a trailing partial block is not addressable, wrong buffer size is an error | T (`libs/blkdev` host tests, kernel self-test) |
| Missing disk is explicit: kernel prints `virtio-blk SKIPPED`; ktest accepts that only with `KTEST_NO_DISK=1` | T (both ktest modes run in CI) |
| virtio-blk is polled; interrupt-driven completion and more than one request in flight | P |
| Read-only disk (`readonly=on`): writes return `ReadOnly`, reads work | P (logic T in host tests; no ktest boots a read-only disk) |
| Crash consistency: kill QEMU at random points during writes, remount, replay the journal, run an offline check; metadata must be consistent (ch. 42) | P |
| Journal write ordering: data/metadata blocks reach the disk before the commit record; flush (virtio-blk FLUSH) between them | P |
| Torn and misdirected writes, bit rot: per-block checksums that include the block's own address (ch. 44) | P |
| Lost write detection (checksums on the parent pointer) | P |
| Out of space and out of inodes return errors and leave the filesystem consistent | P |
| Unlink of an open file: data lives until the last close; link counts correct (ch. 39-40) | T (vfs pins + fsserver tests; boot-tested through vfsd) |
| File service (vfsd): badge-identified sessions, per-session handle tables (bounded), access modes enforced, shared-buffer transfers with bounds checks, strict wire decoding, timeouts on every call, dead client dropped and its files released | T (host: fsproto/fsserver tests incl. random-request run; boot: vfs-demo with two clients) |
| vfsd storage is in memory only; persistence arrives with the ffs/virtio-blk work | P |
| Unlink of an open file: data lives until the last close; link counts correct (ch. 39-40) | P (in-memory VFS has link/unlink; open-file semantics not modelled) |
| `rename` is atomic: after a crash the old or the new name exists, never neither | P |
| Directory cycles and `..` handling; path longer than limit; names with `/` or NUL | partial (VFS path normalisation T; limits P) |
| Fuzzing the on-disk parser (`forbid(unsafe_code)`, cargo-fuzz) (#5) | partial (cargo-fuzz scaffolding and CI for the elf, fdt and fsh parsers, seed corpus replayed by `libs/*/tests/corpus.rs` T; the on-disk FS parser has no target until it exists) |
| Crash consistency: kill QEMU at random points during writes, remount, replay the journal, run an offline check; metadata must be consistent (ch. 42) | T in `libs/ffs/tests/crash.rs`: power cut at every device write of an 18-operation workload (also torn writes and lost/reordered unflushed writes), then mount, replay, `check()` clean and the state equals an operation boundary; crash during the replay itself also tested. Kill-QEMU-at-random-points run P (needs the virtio-blk driver) |
| Journal write ordering: data/metadata blocks reach the disk before the commit record; flush (virtio-blk FLUSH) between them | T in `libs/ffs` (journal, flush, commit record, flush, checkpoint, flush, idle, flush; flush count asserted, and the crash test fails when the pre-commit flush is removed); wiring to virtio-blk FLUSH P |
| Torn and misdirected writes, bit rot: per-block checksums that include the block's own address (ch. 44) | T in `libs/ffs/tests/corruption.rs`: bit flip in every block at four bit positions, misdirected write (injected and copied), torn write: always `Checksum`, never wrong data |
| Lost write detection (checksums on the parent pointer) | P (ffs detects torn and misdirected writes; a write that never happened leaves an old, validly sealed block, which is not yet caught) |
| Out of space and out of inodes return errors and leave the filesystem consistent | T (`libs/ffs/tests/basic.rs`; failed copy-on-write overwrite keeps the old content) |
| Unlink of an open file: data lives until the last close; link counts correct (ch. 39-40) | T at the `libs/ffs` API level (open-handle count; an unlinked-but-open file left by a crash is freed at mount); the in-memory VFS and the syscall layer do not model it yet P |
| `rename` is atomic: after a crash the old or the new name exists, never neither | T (`libs/ffs`: single journal transaction; included in the crash-at-every-write workload, including replace-existing and directory moves across parents) |
| Directory cycles and `..` handling; path longer than limit; names with `/` or NUL | T for `libs/ffs` (rename into own subtree, `..` at root, 59-byte names, 1024-byte paths, NUL and `/` rejected); VFS server enforcement P |
| Fuzzing the on-disk parser (`forbid(unsafe_code)`, cargo-fuzz) (#5) | partial (cargo-fuzz scaffolding and CI for the elf, fdt and fsh parsers, seed corpus replayed by `libs/*/tests/corpus.rs` T; `libs/ffs/tests/fuzz.rs` mounts 4000 randomly mutated images (checksums re-sealed so the structural parser is reached) and exercises them without panics, T; found and fixed an unbounded allocation from a corrupt inode size; a cargo-fuzz target for ffs P) |

### M7 Shell & core utilities — POSIX utility behaviour, LFS for layout
| Edge case | Status |
|---|---|
| Pipelines, redirects, globbing, quoting, `$(( ))` | T (fsh tests) |
| Invalid numeric option values are errors, not silent defaults | T for `head`, `tail`, `grep -A/-B/-C`, `find`, `mkdir -m`, `tree -L`, `fold`, `expand`, `awk` NR tests, `sed` addresses, `xxd -l`, `history`, `expr substr`, `printf` (bash-style: error plus non-zero status), `sort -k`, `cut` lists, `grep -m`, `cal`, `xargs -n`, `find -type`, `exit` |
| Filesystem layout follows FHS (`/bin /etc /home /tmp /var /dev /proc`) per Linux From Scratch ch. 7-8 | P |
| System paths cannot be removed or moved: `/ /bin /etc /dev /home /mnt /opt /root /tmp /usr /var /etc/passwd /etc/group /etc/shadow /home/root` are refused by `libs/vfs` (unlink, rmdir, rename as source or as an existing target, link over) with `Errno::Perm` for every user including root, decided by directory entry and directory identity so relative paths, `..`, trailing slashes and symlinks to them do not get around it; the file service (`fsserver`, EPERM, also before permission errors for `/`, `.` and `..`) and the in-kernel and EL0 shells inherit it. `rm` refuses a protected operand as a whole, naming it (also from a glob, also with `-f`), and removes the other children of a recursive walk while reporting each refusal; exit status is non-zero. The Terminal prompt shows `uid1234` for a uid without a passwd entry; `cd` without arguments reports a missing or unset home | T (`libs/vfs/tests/protect.rs`, `libs/fsh` tests, `libs/fsserver/tests/server.rs`, `libs/ush/tests/shell.rs`). Limits (P): the contents of protected directories are not protected (only the listed paths; `/etc/shadow` is not created by the in-kernel image); writing into `/etc/passwd` is not a removal and is still allowed; a client of the file service refuses by lexical path before asking (symlinks cannot be made over the wire yet; the service still refuses by entry); a protected name that does not exist yet can still be created by rename; the `..` handling of the in-kernel shell's `rm` is lexical |
| Shell and utilities run in EL0 over the file service (#14, #18): `userland/sh` is the shell; `echo cat ls cp mv rm mkdir rmdir touch pwd stat wc head tail grep ps kill sleep uptime true false` are separate EL0 programs (`userland/utils`, one tiny binary each over one runtime crate) started with their arguments by the shell (`SYS_SPAWN_CAPS`); only `cd exit wait jobs help id sh run bg` stay built-in. Each utility is marked confined by the kernel (the console write and read calls and the shell-kill are refused; only the sibling-kill rule is exercised at boot, the refusals themselves are not: P) and gets its standard streams and, when it names files, a delegated file-service session as capabilities (stage header in `libs/utilspec`). Logic lives in the host-tested `libs/ush` over `Sys`, `Streams` and `Procs` traits | T for the logic against the real file-server state machine (`libs/ush/tests`, 23 tests: errors, rm -r guards, cp/mv, > vs >>, files larger than any buffer streamed through pipelines, MAX_PATH names, `$?`, connectors, strict globs, jobs, a stage that cannot start, script nesting), `libs/utilspec` (5) and `libs/fsserver` delegation (6); T at boot (ktest runs a scripted session through vfsd and checks exact output lines, including `ls | grep | wc`, a glob, `cat | head` broken pipe, a 20-stage pipeline refused with EMFILE, `&`/`wait`, `<` and `>`); the in-kernel Terminal still runs the old `fsh`, not this shell: P |
| Pipes: stages run one after another, each stage's stdout is collected in memory (64 KiB limit, overflow is an error that names the limit) and becomes the next stage's stdin; they are not concurrent and nothing streams, there is no kernel pipe object | T (host + boot) for this buffered model; real concurrent pipes need kernel support P |
| Redirects `<` `>` `>>` are real file-service opens (O_READ, O_TRUNC, O_APPEND); every output redirect creates its file even if a later one wins; `2>`, `2>&1`, `>&2`, `&`, `$(..)`, `$VAR`, wildcards and backticks are syntax errors, not approximated (`fsh::parse::parse_strict`; the lenient parser the Terminal uses is unchanged) | T |
| Interactive input (#14, #16): `SYS_CONSOLE_READ` reads the serial console (PL011 FIFO drained in the timer IRQ into the host-tested `libs/conin` ring); blocking with a timeout, kill-safe (the wait wakes at least every tick), lost input is reported once as EOVERFLOW without eating data; line editing (backspace/DEL, ^U, ^W, ^C, ^D, CR/LF, partial lines across reads, type-ahead, overlong and non-ASCII lines rejected not truncated, silent echo for passwords) lives in the host-tested `libs/lineedit`; `sh -i` is the interactive shell | T (conin and lineedit host tests; boot: `contest` checks argument errors and timeouts, the scripted login session types backspaces, ^U, a split line, CR LF, two commands at once and a 250-character line through the real serial line). The in-kernel Terminal still uses `fsh`, and the windowed desktop has no EL0 shell: P |
| `ps` through a real system call (`SYS_PS`, fixed 32-byte records shared via `libs/psinfo`; a buffer that is too small is ERANGE and nothing is written; overlong names are flagged, not silently cut) | T (psinfo codec incl. hostile records; ptrcheck sends hostile pointers and sizes to the call at boot) |
| `kill` only works on processes the shell started or, in a utility, its siblings (kernel rule); other pids give an explicit "not a child of this shell". Spawn passes arguments (strict blob of at most 32 NUL-terminated strings, 1024 bytes, `libs/spawnargs`; `sh` takes `-i [HOME]`); `run`/`bg` programs get no operands | T (spawnargs host tests; boot: `argcheck` verifies empty, UTF-8 and over-limit arguments, `bg spin`, `kill $!`, `wait $!` gives 137) |
| Pipes and redirects: `libs/pipe` (host-tested state machine, `forbid(unsafe)`: ordered, bounded 4 KiB, backpressure, EOF after drain, broken pipe, 12 tests) behind kernel pipe capabilities (`SYS_PIPE`, `SYS_STREAM_READ/WRITE`) so stages stream concurrently; `<`, `>`, `>>` are opened by the stage through its own file-service session; wildcards are strict (`*`, `?`, `[..]`; a pattern with no match is an error); a background `&` job gets no standard input. Also fixed: a receiver woken by an unrelated event (a child exiting) could lose its place in an endpoint queue and miss a reply | T (host tests above; boot as listed) |
| Not done for #14/#18: command history and cursor-key editing in `sh -i` (the line editor handles typing, backspace and a length limit only), `2>` and `2>&1`, pipelines of built-ins, job suspension, the in-kernel Terminal switching to this shell | P |

### M8 Users & login — LFS userland conventions, OSTEP ch. 53 (security intro) as background
| Edge case | Status |
|---|---|
| `/etc/passwd`, `/etc/group` and `/etc/shadow` format and permissions (shadow readable only by authd) | T: strict parser/serializer on the host (`libs/authd`); created at boot by the `installer` program (EL0, as root) with documented public development defaults (README), shadow 0600 owned by the authd account (50:50), checked at boot from outside by `login-demo` (owner, mode). The in-memory file service forgets everything at reboot, so the installer runs every boot: P for a persistent install |
| Password hashing is Argon2id with per-user salt; comparison is constant-time | T on the host (`libs/authd`: own Argon2id and BLAKE2b, matches the RFC 9106 test vector and reference-crate output for 1-4 lanes and 8 KiB to 19 MiB; PHC string parsing strict; comparison without early exit). Boot: the installer hashes 4 accounts in about 0.3-0.4 s on the QEMU guest. The OS has no entropy source, so the dev salts are fixed and public (P); the dev cost is 4 MiB, t=2 because a user image window is 8 MiB, below the OWASP 19 MiB minimum (P) |
| Failed-login rate limiting; no user-enumeration timing difference | T for the backoff state machine on the host. At boot (scripted over the serial console): unknown user and wrong password print the identical "Login incorrect", the 4th failure locks the name, the correct password during the lock is refused with the remaining seconds, and works after the lock (3 s in the dev policy) expires; passwords never appear in the console log. Wall-clock timing equality is not measured P |
| Permission checks on every file operation (owner/group/other, execute on directories) | T on the host (`libs/perm`, `libs/vfs/tests`, `libs/fsserver/tests/perms.rs`, `control.rs`). vfsd now serves each badge as the credentials bound to it by its control channel (the unbadged send cap): unbound badges get EACCES, there is no default root, chmod/chown/whoami/owner are on the wire; T at boot: the session started by login is uid 1000 (`id`), `cat /etc/shadow` and writes to /etc and to another home are denied, a file made by the user is owned 1000:100 and the badge of the closed session is refused. Limits (P): a client that never gets bound only times out; a vfsd serves 8 sessions per lifetime (no shm unmap to reuse slots); the in-kernel shell and ffs do not check |
| Text login (#16): `login` prompts on the console (60 s idle timeout), asks `authd` over IPC (fresh reply endpoint per request, timeouts on send and receive), then starts `sh -i HOME` as the user with a session capability carried to vfsd, waits for it, closes the session | T at boot as above (wrong password, unknown user, lockout, success, shell as the user, session closed). No `su`/`logout` from inside the shell other than `exit`; no password change; the graphical login is in the M9-M11 table |
| setuid-style privilege change is not provided; services get capabilities instead | n/a (design decision) |

### M9-M11 Graphics, GUI, apps
| Edge case | Status |
|---|---|
| Display follows host window size; scale chosen by size | manual only (P) |
| Drawing with zero-size, negative-size, huge or fully off-canvas rects/text/cursor never panics and never writes outside the pixel buffer; clipping correct at all four edges and corners | T (`libs/gfx/tests/draw.rs`) |
| Alpha blend is exact at 0/255, monotone, and alpha > 255 is opaque (no overflow); invalid canvas geometry (negative size, short buffer, small stride) is a `BufferError` | T (`libs/gfx/tests/draw.rs`) |
| Clients cannot draw outside their window or read other windows' buffers (shared memory with read-only mappings for the compositor) | partial: T on the host (`libs/wm/tests/comp.rs`: a client only gets its own bounds-checked surface, every request on another client's window is `NotOwner`, damage rectangles outside the surface are `BadRect`, extreme-coordinate drawing leaves neighbours byte-identical). The shared-memory mapping with read-only compositor mappings does not exist yet P |
| Frozen client does not freeze the compositor (IPC timeouts) | partial: T for the logic (per-client event queue bounded at 64, pointer moves coalesced, overflow dropped and counted, never blocks). IPC send timeouts in a compositor server do not exist yet P |
| Input focus: keystrokes go only to the focused window | T on the host, no compositor server routes real keyboard input yet P (`libs/wm/tests/comp.rs`: focus on create/click/close, raise and client requests never steal it, keys reach only the focused owner, pointer capture while a button is held) |
| Window protocol decoding is strict: unknown opcodes, truncation, trailing bytes, bad titles/keys/flags are errors; no panic on arbitrary bytes | T (`libs/wm/tests/proto.rs`: every truncation, 200k random messages round-trip canonically; not yet a cargo-fuzz target) |
| Geometry and damage math never overflow (extreme origins, sizes up to `u32::MAX`); damage region stays disjoint, never loses a pixel and collapses to its bounding box past the cap | T (`libs/wm/tests/geom.rs`, bitmap-model comparison); partial repaint equals full repaint after move/raise/lower/resize/close/cursor moves, scene checksum pinned (`libs/wm/tests/comp.rs`, headless in-memory framebuffer) |
| Widget toolkit: layout never overflows or leaves its container, focus ring wraps/skips disabled/survives removal, hit-test topmost with clip and disabled | T (`libs/widget/tests/layout_focus_hit.rs`, `ui.rs`) |
| Text input: caret and selection always on char boundaries (multi-byte, emoji), byte limit all-or-nothing, control characters rejected, word movement, scrolling, zero-width field | T (`libs/widget/tests/text.rs`, 50k random edits). Caret moves by scalar value, not grapheme cluster; the widget crate still measures with the 8x8 font (the desktop's anti-aliased fonts are in `gfx`, not yet used by `widget`) |
| Compositor renders correctly on the target, headless | T (boot test: EL0 program `userland/wmdemo` builds the `wm::scene` demo scene with the real compositor, renders it through `gfx` into a heap framebuffer on aarch64 and checks the FNV-1a pixel checksum against the host-pinned constant; `scripts/ktest.sh` asserts the line) |
| Anti-aliased text: proportional UI font and monospace terminal font from baked OFL atlases; even spacing (fractional advances, 4 sub-pixel phases, no kerning); measure/fit/ellipsize/wrap with edge cases (empty, zero or negative width, word wider than the line, multi-byte, hard newlines); characters the font lacks and control characters draw a visible box of digit width; damaged font blobs are errors, never panics | T (`libs/gfx/tests/font.rs`, including random byte corruption of a blob and clipping at all four edges). Fixed sizes only; Latin-1 plus a few symbols; no kerning, no right-to-left, no combining marks |
| AA shapes: rounded rects, strokes, soft shadows (cost proportional to the perimeter), discs, rings, capsules, dithered gradient, arrow pointer: exact integer maths, symmetric corners, clipped, no panic on extreme or degenerate input | T (`libs/gfx/tests/shapes.rs`) |
| Desktop (`libs/deskui`): partial repaint equals full repaint after pointer moves, window drags, raises, resizes, maximise, close, dock open, timers and screen resizes; a pointer move repaints at most two pointer rectangles; a second tick repaints only the clock and the monitor (the pinned demo scene is now the signed-in session of alice with tray, network and clock); focused and unfocused windows differ (button colours, title bar); windows stay reachable and above a minimum size; the About window is sized from its wrapped text; the System Monitor shows a value for every label, also for all-zero statistics | T (`libs/deskui/tests/desk.rs`) |
| Desktop renders identically on the host and on aarch64, headless | T (`libs/deskui/tests/render.rs` pins the FNV-1a checksum of `deskui::scene::render_demo` and writes `target/tmp/desktop-demo.png` (also .ppm, plus boot and maximised states) for looking at; boot test: `wmdemo` renders the same scene on aarch64 and `scripts/ktest.sh` asserts the checksum line). The kernel's real display path (damage rectangles to virtio-gpu) was checked by hand with a headless QEMU screendump, not by an automated test P |
| HiDPI: native resolution at 2x | T on the host (`libs/deskui/tests/hidpi.rs`): all painting goes through the `Gx` wrapper (logical units times the scale; the identity at 1x, so the 1x checksum is unchanged by it); 2x fonts and pointer are baked by `tools/fontgen` with the same optical size as 1x so logical text widths match; at 2x the layout is the same and every glyph is rasterised at 2x (no pixel doubling); the 2x demo scene checksum is pinned and a PNG is written for inspection. The kernel presents the device-pixel canvas 1:1. Only scales 1 and 2 are supported (`for_scale` returns `None` otherwise). Checked by eye only on the host PNGs and one QEMU screendump at 1x; a 2x QEMU screendump after this change was not taken P |
| Graphical login (`libs/deskui::login`, `desk.rs`): user list and name field, masked password, "Signing in..." painted before the (slow) hash runs, wrong password / unknown user / lockout messages and countdown from `authd`, password wiped after each attempt, Shut down / Restart buttons, clock | T on the host (`libs/deskui/tests/session.rs`, `screens.rs` writes PNGs; real Argon2id in `libs/session/tests`). Development accounts only (root/ferrite, alice/wonderland, bob/builder: the README table); there is no account creation, no password change and no persistent account store at boot (accounts are built into the kernel image with a precomputed shadow) P. Verified at boot by hand: headless QEMU with virtio-gpu, screendump, typed keys through the QEMU monitor (login screen, sign in as alice, the Terminal, Alt-Tab) |
| Session: after login the top bar shows the user, the Terminal is `fsh` running as that user (uid/gid, home, `alice@ferrite:~$`, `#` only for root) on a `Vfs` that enforces `libs/perm` (search/read/write/sticky bit/chmod/chown/new-node ownership); log out and lock from the user menu; `exit` in the Terminal logs out; history, aliases, cwd and environment do not leak between sessions | T on the host (`libs/vfs` session tests, `libs/session/tests/session.rs`: alice cannot read `/etc/shadow`, write `/etc`, list `/root` or bob's home, root can, bob cannot read alice's file after she logs out). Limits P: the desktop Terminal's shell is in the kernel and shares the kernel's `Vfs`; it is not the EL0 `sh` with a vfsd session, and `sudo`/`su` do not exist; the lock screen does not stop programs, it only hides the session |
| Tray: clock with date from the PL031 RTC (UTC; if the RTC is before 2020 the bar shows `up HH:MM:SS (no RTC)` from the monotonic timer instead, clearly labelled), power, network, volume, quick-settings popup | T on the host (`libs/deskui/src/clock.rs` civil-date maths incl. leap years, `tests/session.rs`). Power (`libs/power`): QEMU `virt` has no battery, so the real provider reports AC power online and no battery; the battery UI is tested only with a fake provider (percent, charging, low) P on real hardware. Audio (`libs/audio`): there is no audio driver; the mixer shows an honest `no audio device` state and refuses changes; a fake device tests volume, mute and clamping. Network shows the `libs/net` lease (`No adapter` / `No lease` / address) |
| Minimise and Alt-Tab | T on the host (`tests/session.rs`): minimise hides the window from paint, hit-testing and focus and the dock shows it as minimised; a dock click restores and focuses; Alt-Tab is most-recently-used, wraps, commits on Alt release, Escape cancels, a single-window desktop has nothing to switch. Alt-Tab was also used by hand in the QEMU boot above |
| Power buttons | Shut down and Restart call PSCI `SYSTEM_OFF` / `SYSTEM_RESET` (`kernel/src/power.rs`, conduit read from the device-tree `/psci` node). Not exercised by an automated test, and not exercised by hand either P; if the device tree has no PSCI node the desktop stays up and the kernel log says why |
| Compositor server wired into the kernel display path (framebuffer capability, input events, shared-memory surfaces, IPC loop) | not done P: `wmdemo` renders to memory only and nothing is presented; the kernel does not hand the framebuffer or input to user programs, and there is no IPC server around `wm::Compositor` |

### M12 Networking (partly done: #26 virtio-net + stack, #27 ping tool; TCP and sockets are in the M17 table) — OSTEP ch. 48 intro, RFC 791/792/768/826/1071/2131/1035
Design: the virtio-net driver (`kernel/src/virtio_net.rs`, polled, one RX and one TX queue, no offloads) is **in the kernel**, like virtio-blk/gpu/input. This deviates from the "drivers are unprivileged servers" intro: EL0 has no call to map device registers or to get DMA-able memory, and with no IOMMU a process that programs a DMA engine can read all of RAM anyway, so a user-space driver would add IPC without adding isolation. All parsing and protocol logic is in the `forbid(unsafe_code)` host-tested crate `libs/net`; the kernel only moves buffers (`kernel/src/netdev.rs` owns the NIC and the `Stack`, thread `netd` pumps it). A user-space network server is P. The ping tool is an EL0 program (`userland/src/bin/ping.rs`) over two syscalls (`SYS_NET_INFO`, `SYS_NET_PING`); `run` passes no arguments, so it pings the default gateway from the lease.

| Edge case | Status |
|---|---|
| Malformed, truncated and oversized packets are dropped without panic (fuzzed) | T: `libs/net/tests/fuzz.rs` mutates valid Ethernet/ARP/IPv4/ICMP/UDP/DHCP/DNS frames (bit flips, byte stores, truncation, extension, splicing, with and without re-sealed checksums so inner parsers are reached; 24 000 frames into a live stack in four states, 20 000 random buffers into every parser, 40 000 mutated DHCP/DNS messages, a hostile DHCP server) and checks every frame the stack sends back is well-formed; cargo-fuzz targets `net_frame`, `net_dhcp`, `net_dns` in CI (P until they have run on a real CI) |
| Strict parsing: every check has its own error and its own test (checksums, lengths, version, IHL, options, reserved bits, TTL 0, bad source addresses, 802.3/VLAN frames, ARP field values, ICMP code, UDP length/port, DHCP cookie/END/option lengths/duplicates/overload, DNS flags/question/counts/pointers/name limits) | T (`libs/net/tests/proto.rs`, `dhcp.rs`, `dns.rs`; removing the fragment check makes 3 tests fail) |
| IPv4 fragments are rejected explicitly (`Error::Fragmented`), never delivered as if whole; IPv4 options rejected (`Error::Options`); no reassembly | T; reassembly P (not planned: DF is set on everything we send) |
| Real-peer interop: frames captured from QEMU slirp (DHCP OFFER/ACK, ARP replies, echo reply, DNS response) parse strictly and drive the stack to a lease and a ping | T (`libs/net/tests/slirp.rs`, fixtures in `tests/common/slirp.rs`) |
| ARP cache bounded: 8 entries, 60 s lifetime, 3 requests 500 ms apart then a 5 s "failed" memory, eviction only of resolved entries, entries created only for addresses we asked about or that asked about us, forged-request flood cannot displace a pending gateway lookup, sender MAC must equal the Ethernet source | T (`libs/net/tests/arp_cache.rs`, `stack.rs`) |
| ICMP echo: we answer echo requests sent to our unicast address only (never broadcast/subnet-broadcast, no smurf), match replies on id, sequence, source and destination, one outstanding ping with timeout | T (`libs/net/tests/stack.rs`) |
| UDP checksum verified (0 = none accepted for IPv4), never sends checksum 0; only DHCP and the DNS query in flight may receive UDP, everything else is counted and dropped (no ICMP port-unreachable) | T |
| DHCP client state machine: Init, Selecting, Requesting, Bound, Renewing (T1, unicast), Rebinding (T2, broadcast), lease expiry, NAK restart, retransmit with doubling timeout, explicit `Failed` after 5 sends, transaction id and chaddr matched, offered/leased values validated (address, contiguous mask, lease length, T1 < T2 < lease, usable router/DNS) | T (`libs/net/tests/dhcp.rs`, `stack.rs`) |
| DNS stub resolver: A records over UDP, name validation, compression pointers must point backwards, CNAME chain limit, answer count limit, RCODE mapping (NXDOMAIN, SERVFAIL, TC), id/port/source-address match, 3 sends with doubling timeout | T on the host; boot: the kernel resolves example.com through slirp and prints the outcome, but ktest does not assert it (depends on the host's resolver) so the boot row is P |
| virtio-net: device-reported used length and descriptor id are untrusted (bad id or length marks the device broken / drops the frame), header length depends on VERSION_1, no MAC feature means init fails, missing device is an explicit `SKIPPED` | T for the framing rules (`libs/net/tests/proto.rs`); boot: scripts/ktest.sh (also `KTEST_NO_NET=1` for the explicit skip, which CI runs); a misbehaving device cannot be injected, so the broken-device paths are P |
| Boot test against QEMU user networking: DHCP lease 10.0.2.15/24, gateway 10.0.2.2, DNS 10.0.2.3, MAC 52:54:00:12:34:56, kernel ICMP echo to the gateway, EL0 `ping` 3/3 replies | T (scripts/ktest.sh) |
| Sockets / syscall API for user programs beyond `ping`, and TCP | see the M17 table |
| IPv6, ICMP errors generated (unreachable, time exceeded), multicast/IGMP | P (not done) |
| Socket buffers bounded; a flooding peer cannot exhaust kernel memory | T on the host: the stack allocates nothing per packet; event queue 8, ARP 8, RX ring 16 buffers, 8 TCP sockets with fixed buffers and 4 out-of-order ranges each (M17 table). A per-process socket quota is P (one process can take all 8 sockets) |
| Transaction ids and DNS ports come from a xorshift generator seeded with the clock and MAC: not unpredictable, so an on-path or lucky off-path attacker can spoof DHCP/DNS answers | P (an entropy source now exists, virtio-rng, and seeds the TCP initial sequence numbers; DHCP and DNS are not yet seeded from it) |
| DHCP/ARP traffic is not authenticated; a rogue DHCP server on the link wins | n/a (inherent to DHCP) |
| NIC is polled (10 ms `netd` tick, ping spins with `yield_now`): EL0 ping round trips show tick granularity (about 12 ms) while the kernel's own ping shows 0 ms; no interrupt-driven RX, no TX queueing (each send waits for the device) | P |

### M17 Sockets and TCP (partly done) — RFC 9293, 5681, 6298, 7323, 5961, 6528, 8439; OSTEP ch. 48
Design: the TCP engine is `libs/net/src/tcp.rs` (`forbid(unsafe_code)`, no allocation: every buffer is supplied by the caller, so the kernel decides how much memory sockets get). The kernel (`kernel/src/netdev.rs`) gives it 8 sockets with 16 KiB receive and send buffers each, a 2 s MSL, and a seed from the virtio-rng device (`kernel/src/virtio_rng.rs`); with no entropy source TCP stays **off** ("net: TCP disabled: no entropy source") and every socket call returns ENOTSUP (no timer-jitter fallback). Loopback (127/8 and our own address) is handled inside the engine, so it works with no NIC and no lease. User programs get sockets as **capabilities** (`Obj::Socket`, rights send/recv/grant/connect, derivable with fewer rights, passable over IPC): `SYS_SOCKET`, `CONNECT`, `BIND`, `LISTEN`, `ACCEPT`, `SOCK_SEND`, `SOCK_RECV`, `SHUTDOWN`, `RESOLVE`, `NET_DROP` (numbers 40 to 49), every blocking call with a timeout. Creating sockets, resolving and `NET_INFO`/`NET_PING` need the per-process `net_ok` flag: inherited by children, withheld by the `SPAWN_NO_NET` bit of the spawn rights argument, cleared for good by `NET_DROP`. This is a ratchet, not yet the M23 process class (M23.2 is P). Closing the last capability, or the process dying for any reason, makes the pump close the socket (no lock is taken in the drop).

| Edge case | Status |
|---|---|
| RFC 9293 state machine: three-way handshake, simultaneous open and close, half close, FIN in every state, RST handling per state, TIME-WAIT of 2 MSL, closed sockets finish as bounded orphans, listen backlog, accept queue | T (`libs/net/tests/tcp.rs`, 29 packet-level scenarios between two engines over a pipe that can lose, duplicate, reorder, delay and cut; 24 hand-made mutations of the engine each made at least one test fail: RST exactness, challenge rate, ack range, Karn's rule, RTO backoff, partial-ack retransmit, three dupacks, out-of-order merge, window trim, TIME-WAIT RST, persist backoff, backlog, SYN challenge, orphan data, RST rate, SYN retries, ssthresh on RTO; the mutation run is manual, not in CI) |
| NewReno (slow start, congestion avoidance, fast retransmit on 3 duplicate ACKs, fast recovery with partial ACKs), RTO per RFC 6298 (SRTT/RTTVAR, 1 s floor, doubling, Karn), window scaling (shift at most 14, only on SYN), zero-window probes with backoff, out-of-order reassembly (4 ranges, merged, trimmed to the window), bulk transfers byte-exact under loss, duplication and reordering | T (same files) |
| Randomised initial sequence numbers: RFC 6528 (keyed hash over the 4-tuple plus a clock), ChaCha20 generator checked against the RFC 8439 vectors, a seed that is all zero, one repeated byte or a counter is refused (`NoEntropy`), connections never reuse an ISN across sockets in the tests | T for the mechanism (`libs/net/tests/tcp_wire.rs`, `tcp_security.rs`). Whether the virtio-rng bytes are good is the host's business; the kernel only checks they are not obviously broken. Boot: ktest asserts "TCP on", and `KTEST_NO_RNG=1` asserts that TCP is disabled and `socket()` returns ENOTSUP |
| RFC 5961: RST only if the sequence number is exact (otherwise a challenge ACK), SYN in a synchronised state is answered with a challenge ACK, ACK numbers outside the valid range are challenged or dropped, challenge ACKs and RSTs for unknown connections are rate limited, a blind in-window RST does not tear a connection down, data for no socket gets a RST (never a RST for a RST) | T (`libs/net/tests/tcp_security.rs`, 23 tests) |
| Strict segment parser: checksum mandatory, reserved/NS/CWR/ECE/URG bits, illegal flag combinations (SYN+FIN, SYN+RST, no flags...), port 0, option lengths, duplicate MSS/window-scale, options on non-SYN segments, malformed options are each an error | T (`libs/net/tests/tcp_wire.rs`, 12 tests) |
| No panic and no wedge on hostile input: mutated segments of live connections in many states (with and without a repaired checksum) and random buffers | T (`libs/net/tests/tcp_fuzz.rs`: about 36 000 mutated segments, every answer the engine sends must parse, tables stay bounded, a fresh connection still works afterwards). cargo-fuzz targets `net_tcp` and `http` have been run locally (nightly, libFuzzer+ASan, aarch64 macOS, 300 s each, 7 Dec 2026): `http` 50.1 M executions, `net_tcp` 22.1 M executions with random segments (coverage 263 edges, most inputs died in the checksum test) and then 6.0 M with a harness that repairs the checksum on request (coverage 649 edges, 3165 features), no crash, hang or out-of-memory in `libs/net`; the only finding was a harness bug (it leaked its buffers per input), fixed. Not run in CI yet and no long (hours) run: P |
| Bounded resources: 8 sockets, fixed buffers, 4 out-of-order ranges per socket, 8 loopback segments in flight, backlog at most 8, no allocation per segment | T on the host (`tcp.rs`, `tcp_security.rs`); boot: `netcheck` fills the socket table and gets ENOBUFS. A per-process quota is P: one process can take all 8 sockets |
| TCP through the stack: ARP is resolved before the first SYN (no 1 s retransmission wait), segments from broadcast, loopback, own or subnet-broadcast sources or to other addresses are dropped, nothing is accepted before a lease or before TCP is enabled, loopback works without a lease or a gateway | T (`libs/net/tests/tcp_stack.rs`, against a simulated gateway that runs a TCP peer) |
| Socket syscalls from EL0: data transfer of 40 000 bytes byte-exact over loopback, EOF after shutdown, ETIMEDOUT on a poll and on a timed wait, ECONNREFUSED, EBADF for unknown handles and non-sockets, EPERM for missing rights, EFAULT for unmapped buffers, EINVAL for bad lengths, ports and timeouts, ENOBUFS when the table is full | T boot (`userland/src/bin/netcheck.rs`, run by `scripts/ktest.sh`, also with `KTEST_NO_NET=1`) |
| No ambient network access: a child spawned with `SPAWN_NO_NET`, and a child of a process that called `NET_DROP`, get EPERM from socket, resolve, net_info and ping; sockets a process already holds keep working after the drop | T boot (`netcheck`). Enforcement by the M23 process class and manifest is P |
| Kill-safe: a process blocked in `accept` is killed, its socket capability is released, the listener is closed and freed; at the end of boot no socket capability is alive | T boot (`netdev::tcp_selftest`, `main.rs` leak check) |
| Tools: `nc` (`-l PORT` or `HOST PORT [WORD...]`, arguments only, retries a refused connect for 2 s), `wget [-p] http://...` (HTTP/1.0 GET; reports status, byte count and CRC-32), `host NAME` | `nc`: T boot over loopback. `wget`: T boot against a Python HTTP server on the host through QEMU slirp (300 000 random bytes, count and CRC-32 compared with the host's; explicit SKIPPED without NIC or TCP). `host`: P (builds; the boot test resolves through the kernel but does not run the tool) |
| HTTP parsing: URL (http only, https refused by name, userinfo, bad ports, bad hosts, CR/LF and control characters, over-long), strict response head (status line, CRLF only, header names and values, duplicate or invalid Content-Length, chunked refused, 8 KiB head limit), body length accounting | T (`libs/net/tests/http.rs`). No redirects are followed, no TLS, no chunked bodies |
| Not done | delayed ACKs, Nagle, SACK, timestamps and PAWS, ECN, urgent data, IPv6, UDP sockets, interrupt-driven RX (blocking calls poll: they yield for 50 ms, then sleep a tick between tries), `SO_REUSEADDR`, a connect that times out leaves its attempt running until the socket is closed, per-process socket quota, the network stack as an unprivileged server (it is in the kernel), `netd` host policy for sandboxed apps (M23.12) |

### M18 Crypto and secure transport (partly done: primitives only) — RFC 8439, 7748, 8032, 5869, 2104, 8446 section 7.1; FIPS 180-4, 197; NIST SP 800-38D
Design: `libs/crypto` is `no_std`, allocation-free and `forbid(unsafe_code)`, written from scratch with no dependencies. Its API is listed at the top of `libs/crypto/src/lib.rs`: streaming hashes behind a `Hash` trait, `Hmac<H>`, HKDF with the TLS 1.3 `expand_label`/`derive_secret` helpers, the two AEADs with the same in-place, detached-tag `seal`/`open` shape (a failed `open` returns `AuthFailed`, leaves the buffer byte-for-byte unchanged and releases no plaintext), X25519 and Ed25519. Secret-dependent code has no branch or index that depends on a secret: tag compares fold every byte, field and scalar selection uses masks, AES has no table (the S-box is computed as a GF(2^8) inverse), GHASH is a masked bit-serial multiply. This is **by construction and review, not measured** (no dudect or similar). Nothing erases secrets on drop (that needs `unsafe` or a dependency). The expected values come from official vectors where this table says so, and otherwise from independent implementations run once offline (Python `hashlib`/`hmac`, OpenSSL for ChaCha20, the RustCrypto and dalek crates for the AEADs, X25519 and Ed25519, Python big integers for Poly1305 and scalars mod L) and embedded as hex in `libs/crypto/tests/common/`; that differential run is not part of CI.

| Edge case | Status |
|---|---|
| SHA-256/384/512: FIPS 180 `abc`, empty and two-block messages, one million `a`, every message length 0 to 300 (all padding boundaries) for all three hashes checked against Python `hashlib` through a digest of digests, streaming in odd chunk sizes, `Clone` forks a running state | T (`libs/crypto/tests/hashes.rs`). These are the FIPS examples plus differential checks, **not** the full NIST CAVP response files: P |
| HMAC: RFC 4231 cases 1 to 7 (including the 131-byte keys and the long data), empty and block-size-boundary keys against Python `hmac`, SHA-256/384/512; `verify` is constant time and refuses truncated tags | T (`hashes.rs`) |
| HKDF: RFC 5869 A.1 to A.3 and more cases for SHA-256/384/512 against Python, TLS 1.3 `HKDF-Expand-Label` and `Derive-Secret` including the RFC 8448 early secret and `derived` values, explicit errors for output over 255 blocks, a PRK shorter than the hash, label over 249 bytes, context over 255 bytes | T (`hashes.rs`). The rest of the RFC 8448 key schedule is checked by the TLS crate, not here |
| ChaCha20, Poly1305, ChaCha20-Poly1305 (RFC 8439): sections 2.3.2, 2.5.2, 2.6.2 and 2.8.2 vectors, keystream against OpenSSL, 39 Poly1305 cases from a big-integer model (including all-0xff keys and messages that reach the 2^130 - 5 boundary), 20 AEAD cases against the RustCrypto crate, a block counter that would wrap is refused | T (`libs/crypto/tests/chacha_poly.rs`). RFC 8439 appendix A vectors other than the above are not all included: P |
| AEAD tamper: flipping every single bit of the tag, of the ciphertext and of the AAD, a truncated or extended AAD or ciphertext, a wrong nonce and a wrong key all fail with `AuthFailed`, and the buffer is identical afterwards | T for both AEADs (`chacha_poly.rs`, `aes_gcm.rs`, 912 plus 128 plus 96 bit flips on the RFC message) |
| AES-128/256 and GCM: FIPS 197 block vectors, the NIST/McGrew-Viega test cases 1 to 6 and 13 to 18 (empty message, one block, 60-byte message with AAD, **8-byte and 60-byte IVs** through the GHASH-derived J0), 40 cases against the RustCrypto `aes-gcm` crate | T (`libs/crypto/tests/aes_gcm.rs`). AES-192 (cases 7 to 12) is not implemented. TLS uses 12-byte nonces only. **Slow**: about 1 MB/s on the host, because it is table-free and bit-serial; ChaCha20-Poly1305 is the cipher to prefer |
| X25519 (RFC 7748): section 5.2 vectors, iterated 1 and 1000 times, the 6.1 Diffie-Hellman example, 24 random pairs and 8 base-point cases against `x25519-dalek`, bit 255 of `u` ignored, non-canonical `u` reduced, the all-zero output refused (`ZeroSharedSecret`) for u = 0, 1, p-1, p, p+1 and both points of order 8 for four scalars each (the test fails if one of these constants is wrong, since a wrong one would not be refused) | T (`libs/crypto/tests/x25519.rs`). The one million iteration test is `#[ignore]`d; it was run once (74 s) and matched `x25519-dalek` |
| Ed25519 (RFC 8032): section 7.1 tests 1 and 2, 16 random keys and messages (0 to 1000 bytes) byte-identical to `ed25519-dalek` for public key and signature, signing is deterministic, every bit flip of signature, key and message fails | T (`libs/crypto/tests/ed25519.rs`). RFC 8032 tests 3 to 5, 1024 and SHA(abc) are not included: P |
| Ed25519 strictness: S not below L (S + L, S = L, S = 2^256 - 1) is `NonCanonicalScalar`; a public key or R that is not canonical (y >= p, x = 0 with the sign bit), not on the curve, or of small order (identity, order 2, both order 4 points, order 8 points with both signs, checked as [8]P = identity) is refused; the lax-verifier forgery with an identity key does not verify; verification is cofactorless and compares the encoding of [S]B - [k]A with R | T (`ed25519.rs`). The constants d, 2d, sqrt(-1) and the base point are recomputed in the tests (d = -121665/121666, sqrt(-1)^2 = -1, B on the curve, [L]B = identity), and scalar reduction and multiplication mod L match Python big integers. The edge cases were derived by hand; the Wycheproof JSON sets were **not** run: P |
| Constant time | By construction and review only. No timing measurement: P. No secret zeroization on drop: P |
| Speed (host, macOS arm64, the `cargo test` profile: opt-level 2 with overflow checks, not the kernel): SHA-256 about 280 MB/s, ChaCha20-Poly1305 about 390 MB/s, AES-128-GCM about 1 MB/s, X25519 64 us, Ed25519 sign 200 us and verify 220 us (`cargo test -p crypto --test speed -- --ignored --nocapture`) | Measured on the host only; aarch64 EL0/EL1 timings are P |
| Fuzzing of the primitives | P (nothing here parses untrusted structures except Ed25519 point and scalar decoding, which the tests above cover by hand) |
| Not done in this table | TLS 1.3 client and server, certificate chain and X.509 validation, ECDSA/RSA (none until differential tests exist), the CSPRNG hookup to virtio-rng for key generation, HTTPS in `wget`, signed install records using Ed25519 |

### M13 Hardening & release — OSTEP ch. 26-32 on SMP
| Edge case | Status |
|---|---|
| SMP: every lock-order and IRQ-masking assumption in `sched.rs` and `ipc.rs` (currently "syscalls run with interrupts masked, one CPU") is revisited; those comments name #28 | P |
| Data-race checking of host crates under Miri | P |
| ASLR, PAC/BTI | P |

### M23 Sandboxing — design: [SANDBOXING.md](SANDBOXING.md); Saltzer-Schroeder, seL4/Capsicum/pledge lineage
The manifest crate and the first kernel enforcement step (`libs/sandbox`: class, uid, spawn policy, limits) exist. T below means a host test (named) or a boot test in `scripts/ktest.sh` fails when the behaviour breaks; everything else about enforcement in the kernel, `vfsd` or `appd` is P because it does not exist.

| # | Task | Done when |
|---|---|---|
| M23.0 | `libs/manifest`: strict manifest parser, validator, capability attenuation | host tests below (done) |
| M23.1 | `libs/sysfilter` class tables with ratchet lattice test | no syscall allowed to a class that its parent class lacks |
| M23.2 | kernel process class, job, usage counters; filter in `dispatch` | app calling `PS`/`NET_*`/`CONSOLE_READ`/unknown is killed with 137 and logged. **Partly done**: class, uid (inherited; nothing can change it yet), spawn depth and job id are recorded per process in `Thread` and readable with `SYS_SANDBOX_INFO` (T: boot test `sandbox-probe`); usage counters and the syscall filter are P |
| M23.3 | job limits charged in the kernel (memory, processes, handles, shm, spawn depth) and a system reserve | memory bomb and spawn bomb end in errors, the system still works. **Partly done**: 32 processes per job, spawn depth 4, and a reserve of 16 of the 128 threads that unprivileged spawns cannot take; a spawn bomb and a spawn chain stop with EAGAIN (T: `libs/sandbox/tests/policy.rs` boundaries, boot test `sandbox-probe`); memory, handles and shm limits are P |
| M23.4 | Spawner capability replaces name-based `SYS_SPAWN` | an app cannot start `authd`/`vfsd`/`init`; child never exceeds parent. **Partly done** with a name list instead of a capability: `authd`, `vfsd`, `init`, `installer`, `login` can be started only by a system process (T: `system_programs_only_from_system`, boot test `sandbox-probe`: EPERM, logged, counted); a child's class is never above its parent's (T: `unprivileged_children_inherit_and_never_gain`); the Spawner capability itself is P |
| M23.5 | IPC rate limit, no `R_GRANT` on service-issued caps, revocation, generation-tagged handles | flood and forwarded-cap tests |
| M23.6 | `resolve_beneath`, per-session root, confined sessions refuse absolute paths | model-based traversal test |
| M23.7 | `SYS_SHM_UNMAP`, dynamic sessions, per-app session cap, per-uid storage quota | no permanent slot retirement |
| M23.8 | control-channel bind delegation by uid range | `appd` cannot bind uid 0 |
| M23.9 | `appd` v0 and install record parser (`libs/instrec`) | sample app runs with only its private dir |
| M23.10 | audit ring + `auditd` | boot test asserts audit lines |
| M23.11 | break-glass: feature + boot flag, loud, taints processes | release image has no dev symbol |
| M23.12 | per-job CPU share (needs M15), `netd` host policy (needs M17), compositor window cap and trusted path (needs M16), signed records (needs M18) | see SANDBOXING.md section 7 |
| M23.13 | escape suite and sandbox fuzz targets required in the CI matrix | CI fails if they do not run |

| Edge case | Status |
|---|---|
| Manifest is accepted only in its one canonical text: comments, blank lines, reordering, duplicates, CR/tab/non-ASCII, missing final newline are errors naming the line | T (`canonical_form_only`, `byte_level_rejections`, `capability_order_is_strict`, `size_and_shape_limits`) |
| Every limit is mandatory and range-checked at its exact boundaries; zero memory/threads/handles/CPU/IPC rate is refused (no quota-free app) | T (`numbers_are_strict`) |
| Every truncation of a valid manifest is rejected; any single-byte edit is either rejected or already canonical; random and mutated input never panics and accepted text re-encodes byte-identically | T (`every_truncation_and_single_byte_edit_is_handled`, `property_mutated_text_never_panics_and_accepts_only_canonical`, `property_text_round_trip`) |
| Host patterns have no spelling for "any host", IP literals or loopback names; a wildcard covers subdomains only, on a label boundary, and a narrower wildcard never covers a wider one | T (`hosts_have_no_spelling_for_any`, `host_coverage_table`) |
| A kill takes effect by the next timer tick however many processes are runnable (killed processes are scheduled first) and the boot test waits for teardown as a condition (`sched::pending_teardown`), not for a number of ticks | T (boot test `selftest: kill OK`; fails if the killed-first rule is removed) |
| Reserved services (`authd`, `vfsd`, `init`, ...) cannot be requested; app ids and service names are strictly validated | T (`reserved_services_cannot_be_requested`, `ids_and_names`) |
| spawn caps and spawn depth must agree; helper has no window; an app cannot spawn itself | T (`cross_field_rules`) |
| `covers` is reflexive and transitive; unrelated capabilities never cover each other | T (`property_covers_is_a_preorder`, `property_unrelated_caps_do_not_cover`) |
| Install-time grant partitions the request and is never wider than what was approved | T (`grant_partitions_and_never_widens`) |
| Spawn check: escalation named, depth strictly decreases, limits within parent's, child must be on the parent's spawn list | T (`spawn_rules`, `spawn_depth_and_limits`, `property_spawn_never_escalates_and_depth_terminates`) |
| cargo-fuzz target `manifest` (canonical re-encoding, grant invariants) | P: builds, not yet run on CI (same status as the net targets) |
| Signed install record, hash check, version monotonic | P (needs Ed25519, M18) |
| Kernel: unknown syscall number ends the process, not `ENOSYS` | P |
| Kernel: ambient calls (`PS`, `NET_*`, `CONSOLE_READ`, console `WRITE`, name-based `SPAWN`) unreachable to apps | P |
| Per-job memory, process, handle, shm limits; kernel heap exhaustion is `ENOMEM` for charged allocations | P |
| Spawn bomb leaves a reserve so `init` and `login` still start | P |
| IPC flood is rate-limited; a forwarded service capability is refused | P |
| Stale handle after slot reuse is `EBADF` | P |
| File service: confined session cannot leave its root by `..`, absolute path or absolute symlink; hard links across roots refused | P |
| File service: control channel binds only uids in the delegate's range | P |
| File service: session slots are reusable (shm unmap); one app cannot starve the session table | P |
| netd: host allow-list is applied to the name, the resolved address is pinned, private/loopback results refused | P |
| Trusted path: app cannot draw a login prompt or read console input | P |
| Audit ring never blocks; overflow increments a dropped counter | P |
| Break-glass is a build feature and a boot flag, prints a banner, taints processes | P |
| Escape suite (all rows of SANDBOXING.md 9.1) passes in every CI cell | P |
| No claim against hardware side channels, kernel/TCB bugs, DMA, malicious user grants | n/a (documented limits) |

## Security principles
- `unsafe` only in small documented modules; `unsafe_op_in_unsafe_fn` denied; SAFETY comments required (clippy `undocumented_unsafe_blocks`).
- W^X, per-process address spaces, guard pages, capability handles (no ambient authority), validated user pointers.
- Parsers (FS, ELF, network) are `forbid(unsafe_code)` and fuzzed.

## Dependency policy
See DEPENDENCIES.md. Pure-Rust, `no_std`, minimal. No `-sys` crates, no libc, no C/C++ build chains (enforced by `cargo deny`).

## Status notes

Completed tasks (closed via PR): #6 frame allocator, #9 exception vectors + fault reporting, #10 GICv3 + timer tick, #19 virtio-input, #20 virtio-gpu.
Partly done (kept open): #3 (identity map with W^X; higher-half still to do), #4 (heap and guard pages done), #14/#18 (an EL0 shell with separate utility programs, concurrent pipes, redirects and strict globs over the file service is boot-tested; no history or cursor-key editing yet, and the Terminal still uses the in-kernel `fsh`), #21 (done: canvas + anti-aliased fonts are the host-tested `gfx` crate, the desktop is the host-tested `deskui` crate).
Partly done (kept open): #26/#27 (virtio-net driver, host-tested network stack with ARP/IPv4/ICMP/UDP/DHCP/DNS and an EL0 ping tool, boot-tested against QEMU slirp; TCP, TCP sockets and the nc/wget/host tools are described in the M17 table, UDP sockets and IPv6 are not done).
Completed tasks (closed via PR): #3 higher-half kernel with W^X (see the M2 table for what is still P), #6 frame allocator, #9 exception vectors + fault reporting, #10 GICv3 + timer tick, #19 virtio-input, #20 virtio-gpu.
Partly done (kept open): #4 (heap and guard pages done), #14/#18 (shell and utils run in-kernel as the `fsh` crate; userspace port comes with M4/M5), #21 (done: canvas + font are the host-tested `gfx` crate).
