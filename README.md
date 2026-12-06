# Ferrite OS

A from-scratch, memory-safe operating system in Rust (aarch64). See [docs/ROADMAP.md](docs/ROADMAP.md).

## Run (needs qemu-system-aarch64)
```
cargo krun      # boots Ferrite in a QEMU window: desktop, mouse, keyboard
sh scripts/ktest.sh   # headless boot test (what CI runs)
cargo kbuild    # build only
cargo hosttest  # host-side unit tests of no_std libraries
```
Display: virtio-gpu follows the QEMU window size (resize, fullscreen); screens 2560x1400 and larger use a 2x UI scale.
If the host backend does not report resizes, the guest uses the size set with ${'`-device virtio-gpu-device,xres=W,yres=H`'}.

In the window: drag windows by their title bar, drag the bottom-right grip to resize, green dot = maximize, red dot = close,
click the dock to open apps, type in the Terminal
(try `help`, `mem`, `uptime`, `shutdown`). Ctrl-Alt-G releases the mouse if QEMU grabs it.

## Text login

Boot test: `sh scripts/ktest.sh` boots with `-append "ferrite.login-test=1"` and a feeder types a scripted session into the serial console
(unknown user, wrong passwords, lockout, a real login, shell commands, line editing).
Interactive: `ferrite.login=1` (QEMU `-append`, with a display) starts `login-demo --interactive` on the serial console: the first-boot installer creates
`/etc/passwd`, `/etc/group` and `/etc/shadow`, authd serves logins and `login` starts `sh -i` as the user. The file service is in memory, so
accounts are recreated at every boot.

**Development accounts (public, for development only; the salts are fixed because the OS has no entropy source yet):**

| user | password | uid:gid | notes |
|---|---|---|---|
| root | `ferrite` | 0:0 | home `/root` |
| alice | `wonderland` | 1000:100 | groups users, wheel |
| bob | `builder` | 1001:100 | group users |
| authd | none | 50:50 | service account, owns `/etc/shadow` (0600) |

They live in `libs/authd/src/defaults.rs`. Passwords are hashed with Argon2id (4 MiB, 2 passes: below OWASP's 19 MiB minimum because a user
program's image has an 8 MiB window) and 3 failed attempts are free; the 4th locks the name for 3 s, then 6 s, 12 s and so on.

## Status
M0 foundations, M1 boot, M2 memory (higher-half kernel in TTBR1 with W^X and no identity map, frame allocator, heap), M3 traps/GICv3/timer done; an EL0 shell (`userland/sh`, logic in `libs/ush`) runs scripts with built-in utilities over the file service (boot-tested); the Terminal runs `fsh`, a Rust shell with 180+ Linux-style commands (pipes, redirects, globs, `$(..)`, tab completion, history) over an in-memory filesystem (`libs/vfs`, `libs/fsh`, host-tested); visual desktop on virtio-gpu (ramfb fallback) + virtio-input; virtio-net with a host-tested `no_std` network stack (ARP, IPv4, ICMP, UDP, DHCP, DNS; no TCP yet) and an EL0 `ping` tool, boot-tested against QEMU user networking.
