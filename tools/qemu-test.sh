#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Boots PetrelOS in QEMU with the phone's kernel, and checks what PID 1 does.
#
#   tools/qemu-test.sh <kernel Image> <petrel-init for aarch64>
#
# The virtual disk stands in for the phone's storage: it must be locked, and stay unchanged.
set -euo pipefail
cd "$(dirname "$0")/.."
kernel=$1 init=$2
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cargo run --quiet --release -p petrel-image -- build --kernel "$kernel" --init "$init" \
	--modules boot/modules-qemu.txt --deny boot/modules-deny.txt \
	--out "$work/boot.img" --kernel-out "$work/Image"

head -c 4M /dev/urandom > "$work/disk"
before=$(sha256sum < "$work/disk")

# The failsafe ends the test: PID 1 restarts the machine, and -no-reboot turns that into an exit.
status=0
timeout --foreground 150 qemu-system-aarch64 -machine virt,gic-version=3 -cpu max -smp 2 -m 2G \
	-nographic -monitor none -no-reboot -kernel "$work/Image" \
	-drive "file=$work/disk,format=raw,if=none,id=disk" -device virtio-blk-pci,drive=disk \
	-append "earlycon=pl011,0x9000000 keep_bootcon loglevel=7 petrel.failsafe=2" \
	> "$work/log" 2>&1 < /dev/null || status=$?

failed=0
check() { # check <description> <pattern>
	if grep -qE "$2" "$work/log"; then echo "ok      $1"; else echo "FAILED  $1"; failed=1; fi
}
check "PID 1 starts" 'petrel-init: PetrelOS .* starting'
check "all modules load" 'petrel-init: modules: [1-9][0-9]* loaded, 0 failed'
check "the disk is locked" 'petrel-init: storage: vda is read-only'
check "USB waits for its driver" 'petrel-init: stage 1: WaitingForUsbDriver'
check "the failsafe restarts" 'petrel-init: failsafe: nobody connected'
if grep -qE 'NOT LOCKED|petrel-init: panic|Kernel panic|Attempted to kill init' "$work/log"; then
	echo "FAILED  no panic, no unlocked storage"
	failed=1
fi
if [ "$status" != 0 ]; then echo "FAILED  clean restart (QEMU ended with $status)"; failed=1; fi
if [ "$before" != "$(sha256sum < "$work/disk")" ]; then echo "FAILED  the disk changed"; failed=1; fi

if [ "$failed" = 0 ]; then
	grep 'petrel-init: ' "$work/log"
else
	tail -n 150 "$work/log"
fi
exit "$failed"
