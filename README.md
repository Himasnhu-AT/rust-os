# Ferrite OS

A from-scratch, memory-safe operating system in Rust (aarch64). See [docs/ROADMAP.md](docs/ROADMAP.md).

## Run
```
cargo krun      # builds the kernel and boots it in QEMU (needs qemu-system-aarch64)
cargo kbuild    # build only
cargo hosttest  # host-side unit tests of no_std libraries
```
Exit QEMU with Ctrl-A X if it hangs.
