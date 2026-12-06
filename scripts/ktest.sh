#!/bin/sh
# Headless boot test: builds the kernel, boots it in QEMU (serial only) and checks for the success banner.
# Add "--features fault-test" style checks separately. Exit status is the kernel's semihosting status.
set -eu
cd "$(dirname "$0")/.."
cargo kbuild
# A zeroed 8 MiB raw disk is attached as virtio-blk. KTEST_NO_DISK=1 boots without a disk instead and
# then requires the kernel's explicit "virtio-blk SKIPPED" line; there is no other way to skip the disk test.
dir=$(mktemp -d)
log=$dir/log
disk=$dir/disk.img
trap 'rm -rf "$dir"' EXIT
dd if=/dev/zero of="$disk" bs=1048576 count=8 2>/dev/null
disk_args="-drive if=none,id=d0,file=$disk,format=raw -device virtio-blk-device,drive=d0"
if [ "${KTEST_NO_DISK:-0}" = 1 ]; then disk_args=""; fi
status=0
# shellcheck disable=SC2086
timeout 120 qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 512M -nographic -semihosting $disk_args \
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
echo "$out" | grep -q "selftest: kernel stack guard pages OK"
echo "$out" | grep -q "hello from EL0!"
echo "$out" | grep -q "hello from a real ELF in EL0!"
echo "$out" | grep -q "data segment ok"
echo "$out" | grep -q "ptrcheck: all hostile pointers rejected"
echo "$out" | grep -q "ipc-demo: done"
echo "$out" | grep -q "init: crasher failed permanently after 3 restarts"
echo "$out" | grep -q "init: svc-ok ready"
echo "$out" | grep -q "init: svc-dep ready"
# a dependent starts only after its dependency reported ready
ok_line=$(echo "$out" | grep -n "init: svc-ok ready" | head -1 | cut -d: -f1)
dep_line=$(echo "$out" | grep -n "init: starting svc-dep" | head -1 | cut -d: -f1)
[ "$ok_line" -lt "$dep_line" ]
echo "$out" | grep -q "init: svc-late not ready after 200 ms, killing"
echo "$out" | grep -q "init: svc-late exited with status 137"
echo "$out" | grep -q "init: skipping svc-orphan: svc-late is not ready"
echo "$out" | grep -q "init: segv exited with status 139"
# EL0 touching the kernel's higher-half text is a permission fault (DFSC 0b0011xx), not just an unmapped address
echo "$out" | grep -q "user fault in pid [0-9]*: EC=0x24 ESR=0x9200000[def] ELR=0x[0-9a-f]* FAR=0xffffff8040080000"
echo "$out" | grep -q "selftest: higher-half map OK (.* pages audited, .* guard pages unmapped, .* text pages RX, no W+X, identity map removed)"
echo "$out" | grep -q "init: spin exited with status 137"
echo "$out" | grep -q "init: crasher failed with status 1, restart in 10 ms"
echo "$out" | grep -q "init: crasher failed with status 1, restart in 40 ms"
echo "$out" | grep -q "init: all services settled"
echo "$out" | grep -q "echo-client: capabilities, IPC and shared memory OK"
echo "$out" | grep -q "stress: 200 messages from 4 senders OK"
echo "$out" | grep -q "capfill: table limits enforced"
echo "$out" | grep -q "timeouts: recv/send/wait timeouts and kill rules OK"
echo "$out" | grep -q "vfsd: serving"
echo "$out" | grep -q "vfs-client: file API OK"
echo "$out" | grep -q "vfs-client2: isolated session OK"
echo "$out" | grep -q "vfs-demo: file service OK"
echo "$out" | grep -q "selftest: ipc OK"
if [ "${KTEST_NO_DISK:-0}" = 1 ]; then
  echo "$out" | grep -q "selftest: virtio-blk SKIPPED: no virtio-blk device attached"
else
  echo "$out" | grep -q "selftest: virtio-blk OK (.* sectors, first/last/middle patterned and restored"
  # the self-test is non-destructive: the host image must be all zeros again
  [ "$(cksum <"$disk")" = "$(head -c 8388608 /dev/zero | cksum)" ]
fi
echo "$out" | grep -q "selftest: user mode OK"
echo "$out" | grep -q "dtb: .*memory (1073741824, 536870912)"
echo "$out" | grep -q "Hello Ferrite"
echo "boot test passed"
