#!/bin/sh
# Negative boot tests: each feature build breaks one kernel rule on purpose and must stop with the
# specific diagnostic and the expected semihosting exit status (QEMU exit status = kernel's).
set -eu
cd "$(dirname "$0")/.."
target=aarch64-unknown-none-softfloat

# usage: expect <feature> <expected exit status> <expected output line>
expect() {
  feature=$1 want=$2 needle=$3
  cargo build -p kernel --target $target --features "$feature"
  status=0
  out=$(timeout 60 qemu-system-aarch64 -M virt,gic-version=3 -cpu max -m 512M -nographic -semihosting \
    -kernel target/$target/debug/kernel 2>&1) || status=$?
  echo "$out"
  if [ "$status" -ne "$want" ]; then
    echo "fault test $feature FAILED: exit status $status, wanted $want (124 = timeout/hang)"
    exit 1
  fi
  echo "$out" | grep -q "$needle" || { echo "fault test $feature FAILED: missing '$needle'"; exit 1; }
  echo "fault test $feature passed"
}

expect fault-test 2 "EC=0x25"
expect stack-overflow-test 2 "kernel stack overflow in thread [0-9]* 'overflow-test'"
expect stack-overflow-test-boot 2 "kernel stack overflow in the boot stack (kmain)"
expect heap-exhaust-test 1 "^memory allocation of [0-9]* bytes failed"
