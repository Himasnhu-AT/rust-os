# Architecture notes

## Display
- `virtio.rs`: shared virtio-mmio transport (legacy v1 + modern v2).
- `gpu.rs`: virtio-gpu 2D driver. The host window size is read with GET_DISPLAY_INFO; a config-change event triggers a re-query, a new resource and a new scanout (live resize / fullscreen).
- `display.rs`: picks virtio-gpu, falls back to ramfb (fixed 1280x800). The UI renders at a logical size and is pixel-doubled when the screen is >= 2560x1400.
- `gfx.rs`: software canvas with clipping, alpha, rounded rects, text. `desktop.rs`: window manager and apps (moves to userspace in M10).
- Real hardware note: DMA-visible buffers will need cache maintenance (not needed under QEMU TCG).
