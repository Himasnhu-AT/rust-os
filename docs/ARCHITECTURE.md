# Architecture notes

## Display
- `virtio.rs`: shared virtio-mmio transport (legacy v1 + modern v2).
- `gpu.rs`: virtio-gpu 2D driver. The host window size is read with GET_DISPLAY_INFO; a config-change event triggers a re-query, a new resource and a new scanout (live resize / fullscreen).
- `display.rs`: picks virtio-gpu, falls back to ramfb (fixed 1280x800). The UI renders at a logical size and is pixel-doubled when the screen is >= 2560x1400.
- `libs/kvm` (host-tested, `forbid(unsafe_code)`): higher-half layout (VA = KBASE + PA), checked address conversion, AArch64 descriptor encoding, the kernel page-table builder and a W^X auditor. `mm/mmu.rs` owns the static tables and system registers, `boot.rs` turns the MMU on and jumps to the higher half, and `mmu::selftest` re-audits the live tables at boot.
- `libs/gfx` (host-tested, `forbid(unsafe_code)`): software canvas over a `&mut [u32]`/`Vec<u32>` with clipping, alpha, rounded rects, gradients, 8x8 text, cursor. `gfx.rs` in the kernel just aliases it onto a heap `Vec`; `display.rs` owns the raw framebuffer copy. `desktop.rs`: window manager and apps (moves to userspace in M10).
- Real hardware note: DMA-visible buffers will need cache maintenance (not needed under QEMU TCG).
