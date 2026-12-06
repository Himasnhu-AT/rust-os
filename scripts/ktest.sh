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
# A virtio-net NIC on QEMU user networking (slirp: gateway 10.0.2.2, DNS 10.0.2.3, DHCP lease 10.0.2.15).
# KTEST_NO_NET=1 boots without it and then requires the kernel's explicit "virtio-net SKIPPED" line.
net_args="-netdev user,id=n0 -device virtio-net-device,netdev=n0"
if [ "${KTEST_NO_NET:-0}" = 1 ]; then net_args=""; fi
status=0
# shellcheck disable=SC2086
timeout 120 qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 512M -nographic -semihosting $disk_args $net_args \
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
# scripted shell session (sh-demo stores userland/sh/session.sh as /test.sh, sh runs it): every line is an
# exact, whole-line match; the pids and tick counts in the ps lines are matched as numbers
# the serial console ends lines with CR LF; printf (not echo) keeps backslashes in the output intact
clean=$(printf '%s\n' "$out" | tr -d '\r')
sh_line() { printf '%s\n' "$clean" | grep -qxF -- "$1" || { echo "boot test FAILED: missing shell output line: $1"; exit 1; }; }
sh_re() { printf '%s\n' "$clean" | grep -qE -- "$1" || { echo "boot test FAILED: missing shell output matching: $1"; exit 1; }; }
for l in \
  "sh: session start" "/home/user" "hello world" "second line" "a.txt" "b.txt" \
  "-rw-r--r--       24 a.txt" "-rw-r--r--       24 b.txt" "c.txt" "user" \
  "2 4 24 docs/a.txt" "1 2 12" "pipeline-status=0" \
  "cat: /nonexistent: no such file or directory" "cat-status=1" \
  "mkdir: /home/user/docs: file exists" "mkdir-status=1" \
  "rm: docs: is a directory (use -r)" "rm-status=1" \
  "or-ran" "and-ran" 'single $? quoted double 1' \
  "sh: /test.sh:31: syntax error: unexpected EOF while looking for matching quote" \
  "sh: wildcard '*' is not supported (quote it to use it literally)" \
  "nosuchcmd: command not found (programs are started with 'run NAME')" "notfound-status=127" \
  "24576 /big10" "24576 /big11" "nested script ran" \
  "run-status=0" "run: nosuchprog: no such program" "  PID S   TICKS NAME" "killed-status=137" \
  "kill: 1: not a child of this shell (only processes it started can be killed)" \
  "home" "test.sh" "sh: session end" "sh: script finished with status 0" "sh-demo: shell session OK"; do
  sh_line "$l"
done
sh_re "^sh: unsupported expansion '[\$]H' "
sh_re '^\[[0-9]+\] spin$'
sh_re '^ +[0-9]+ r +[0-9]+ spin$'
# commands that must have been refused ran nothing
! printf '%s\n' "$clean" | grep -qxF -- "and-skipped"
! printf '%s\n' "$clean" | grep -qF -- "the shell failed"
# the session ran in order
a=$(printf '%s\n' "$clean" | grep -nxF "sh: session start" | head -1 | cut -d: -f1)
b=$(printf '%s\n' "$clean" | grep -nxF "killed-status=137" | head -1 | cut -d: -f1)
c=$(printf '%s\n' "$clean" | grep -nxF "sh: session end" | head -1 | cut -d: -f1)
[ "$a" -lt "$b" ] && [ "$b" -lt "$c" ]
echo "$out" | grep -q "selftest: ipc OK"
if [ "${KTEST_NO_DISK:-0}" = 1 ]; then
  echo "$out" | grep -q "selftest: virtio-blk SKIPPED: no virtio-blk device attached"
else
  echo "$out" | grep -q "selftest: virtio-blk OK (.* sectors, first/last/middle patterned and restored"
  # the self-test is non-destructive: the host image must be all zeros again
  [ "$(cksum <"$disk")" = "$(head -c 8388608 /dev/zero | cksum)" ]
fi
if [ "${KTEST_NO_NET:-0}" = 1 ]; then
  echo "$out" | grep -q "selftest: virtio-net SKIPPED: no virtio-net device attached"
  ! echo "$out" | grep -q "selftest: net DHCP OK"
else
  # QEMU user networking is deterministic: fixed lease, gateway, DNS server and MAC
  echo "$out" | grep -q "^net: virtio-net up, mac 52:54:00:12:34:56"
  echo "$out" | grep -q "^net: DHCP lease 10.0.2.15 mask 255.255.255.0 gateway 10.0.2.2 dns 10.0.2.3 server 10.0.2.2 "
  echo "$out" | grep -q "selftest: net DHCP OK (ip 10.0.2.15 mask 255.255.255.0 gateway 10.0.2.2 dns 10.0.2.3 mac 52:54:00:12:34:56)"
  echo "$out" | grep -q "selftest: net ICMP OK (kernel ping 10.0.2.2 replied in [0-9]* ms)"
  # the EL0 ping tool: three replies out of three, then a success exit
  echo "$out" | grep -q "ping: PING 10.0.2.2 (default gateway)"
  echo "$out" | grep -q "ping: reply from 10.0.2.2: seq=1 time=[0-9]* ms"
  echo "$out" | grep -q "ping: 3/3 replies from 10.0.2.2"
  echo "$out" | grep -q "selftest: virtio-net OK (DHCP, ARP, ICMP echo from kernel and EL0)"
  # DNS depends on the host's resolver: the line must exist (answer or explicit error), its content is not asserted
  echo "$out" | grep -q "selftest: net DNS "
fi
echo "$out" | grep -q "selftest: user mode OK"
echo "$out" | grep -q "dtb: .*memory (1073741824, 536870912)"
echo "$out" | grep -q "Hello Ferrite"
echo "boot test passed"
