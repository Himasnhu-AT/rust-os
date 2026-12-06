#!/bin/sh
# Headless boot test: builds the kernel, boots it in QEMU (serial only) and checks for the success banner.
# Add "--features fault-test" style checks separately. Exit status is the kernel's semihosting status.
set -eu
cd "$(dirname "$0")/.."
cargo kbuild
out=$(timeout 60 qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 512M -nographic -semihosting \
  -kernel target/aarch64-unknown-none-softfloat/debug/kernel)
echo "$out"
echo "$out" | grep -q "selftest: frame allocator + heap OK"
echo "$out" | grep -q "selftest: timer IRQ OK"
echo "$out" | grep -q "selftest: scheduler OK"
echo "$out" | grep -q "hello from EL0!"
echo "$out" | grep -q "hello from a real ELF in EL0!"
echo "$out" | grep -q "data segment ok"
echo "$out" | grep -q "ptrcheck: all hostile pointers rejected"
echo "$out" | grep -q "init: done"
echo "$out" | grep -q "echo-client: capabilities, IPC and shared memory OK"
echo "$out" | grep -q "selftest: user mode OK"
echo "$out" | grep -q "dtb: .*memory (1073741824, 536870912)"
echo "$out" | grep -q "Hello Ferrite"
echo "boot test passed"
