#!/bin/sh
# Cargo runner for 'cargo krun': boots the kernel with a window, a raw virtio-blk disk and a
# virtio-net NIC on QEMU user networking (DHCP lease 10.0.2.15, gateway 10.0.2.2).
# The disk is target/disk.img (8 MiB, created on first use, kept between runs, gitignored via *.img).
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
disk="$root/target/disk.img"
if [ ! -f "$disk" ]; then
  mkdir -p "$root/target"
  dd if=/dev/zero of="$disk" bs=1048576 count=8 2>/dev/null
fi
exec qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 512M -serial mon:stdio -display cocoa,zoom-to-fit=on \
  -device virtio-gpu-device -device virtio-keyboard-device -device virtio-tablet-device \
  -drive if=none,id=d0,file="$disk",format=raw -device virtio-blk-device,drive=d0 \
  -netdev user,id=n0 -device virtio-net-device,netdev=n0 \
  -device virtio-rng-device \
  -semihosting -kernel "$@"
