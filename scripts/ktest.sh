#!/bin/sh
# Headless boot test: builds the kernel, boots it in QEMU (serial only) and checks for the success banner.
# Add "--features fault-test" style checks separately. Exit status is the kernel's semihosting status.
set -eu
cd "$(dirname "$0")/.."
cargo kbuild
log=$(mktemp)
trap 'rm -f "$log"' EXIT
status=0
timeout 120 qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 512M -nographic -semihosting \
  -kernel target/aarch64-unknown-none-softfloat/debug/kernel >"$log" 2>&1 || status=$?
out=$(cat "$log")
echo "$out"
if [ "$status" -ne 0 ]; then
  echo "boot test FAILED: qemu exited with status $status (124 = timeout/hang)"
  exit 1
fi
echo "$out" | grep -q "selftest: frame allocator + heap OK"
echo "$out" | grep -q "selftest: timer IRQ OK"
echo "$out" | grep -q "selftest: scheduler OK"
echo "$out" | grep -q "hello from EL0!"
echo "$out" | grep -q "hello from a real ELF in EL0!"
echo "$out" | grep -q "data segment ok"
echo "$out" | grep -q "ptrcheck: all hostile pointers rejected"
echo "$out" | grep -q "ipc-demo: done"
echo "$out" | grep -q "init: crasher failed permanently after 3 restarts"
echo "$out" | grep -q "init: all services settled"
echo "$out" | grep -q "echo-client: capabilities, IPC and shared memory OK"
echo "$out" | grep -q "stress: 200 messages from 4 senders OK"
echo "$out" | grep -q "capfill: table limits enforced"
echo "$out" | grep -q "selftest: ipc OK"
echo "$out" | grep -q "selftest: user mode OK"
echo "$out" | grep -q "dtb: .*memory (1073741824, 536870912)"
echo "$out" | grep -q "Hello Ferrite"
echo "boot test passed"
