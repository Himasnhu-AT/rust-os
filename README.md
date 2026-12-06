# Ferrite OS

A from-scratch, memory-safe operating system in Rust (aarch64). See [docs/ROADMAP.md](docs/ROADMAP.md).

## Run (needs qemu-system-aarch64)
```
cargo krun      # boots Ferrite in a QEMU window: desktop, mouse, keyboard
sh scripts/ktest.sh   # headless boot test (what CI runs)
cargo kbuild    # build only
cargo hosttest  # host-side unit tests of no_std libraries
```
In the window: drag windows by their title bar, click the dock to open apps, type in the Terminal
(try `help`, `mem`, `uptime`, `shutdown`). Ctrl-Alt-G releases the mouse if QEMU grabs it.

## Status
M0 foundations, M1 boot, M2 memory (W^X MMU, frame allocator, heap) done; visual desktop preview on ramfb + virtio-input.
