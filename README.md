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

## Status
M0 foundations, M1 boot, M2 memory (W^X MMU, frame allocator, heap) done; visual desktop on virtio-gpu (ramfb fallback) + virtio-input.
