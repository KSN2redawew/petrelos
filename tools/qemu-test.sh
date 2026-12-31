#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Boots PetrelOS in QEMU with the phone's kernel, and checks what PID 1 does.
#
#   tools/qemu-test.sh <kernel Image> <petrel-init for aarch64>
#
# The virtual disk stands in for the phone's storage: it must be locked, and stay unchanged.
# There are two machines at the same time. The first one's image brings no programs, and its failsafe
# ends it. The second one's brings a program that always fails.
set -euo pipefail
cd "$(dirname "$0")/.."
kernel=$1 init=$2
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

build() { # build <name> <option...>
	cargo run --quiet --release -p petrel-image -- build --kernel "$kernel" --init "$init" \
		--modules boot/modules-qemu.txt --deny boot/modules-deny.txt \
		--out "$work/$1.img" --kernel-out "$work/$1.Image" "${@:2}"
}
build plain
# petrel-init refuses to be anything but PID 1.
mkdir "$work/system"
cp "$init" "$work/system/broken"
echo "program broken  # on purpose" > "$work/start"
build start --system "$work/system" --start "$work/start"

head -c 4M /dev/urandom > "$work/disk"
cp "$work/disk" "$work/plain.disk"
cp "$work/disk" "$work/start.disk"

# PID 1 restarts the machine, and -no-reboot turns that into an exit.
boot() { # boot <name> <kernel options>
	local status=0
	timeout --foreground 150 qemu-system-aarch64 -machine virt,gic-version=3 -cpu max -smp 2 -m 2G \
		-nographic -monitor none -nic none -no-reboot -kernel "$work/$1.Image" \
		-drive "file=$work/$1.disk,format=raw,if=none,id=disk" -device virtio-blk-pci,drive=disk \
		-append "earlycon=pl011,0x9000000 keep_bootcon loglevel=7 $2" \
		> "$work/$1.log" 2>&1 < /dev/null || status=$?
	echo "$status" > "$work/$1.status"
}
boot plain petrel.failsafe=2 &
boot start "petrel.failsafe=100 petrel.clock=1000000000" &
wait

failed=0
check() { # check <description> <pattern>
	if grep -qE "$2" "$work/$name.log"; then echo "ok      $1"; else echo "FAILED  $1"; failed=1; fi
}
for name in plain start; do
	echo "--- $name"
	check "PID 1 starts" 'petrel-init: PetrelOS .* starting'
	check "all modules load" 'petrel-init: modules: [1-9][0-9]* loaded, 0 failed'
	check "the disk is locked" 'petrel-init: storage: vda is read-only'
	check "USB waits for its driver" 'petrel-init: stage 1: WaitingForUsbDriver'
	if grep -qE 'NOT LOCKED|petrel-init: panic|Kernel panic|Attempted to kill init' "$work/$name.log"; then
		echo "FAILED  no panic, no unlocked storage"
		failed=1
	fi
	status=$(cat "$work/$name.status")
	if [ "$status" != 0 ]; then echo "FAILED  clean restart (QEMU ended with $status)"; failed=1; fi
	cmp "$work/disk" "$work/$name.disk" || { echo "FAILED  the disk changed"; failed=1; }
done
name=plain
check "the failsafe restarts" 'petrel-init: failsafe: nobody connected'
name=start
check "the clock is set" 'petrel-init: clock: [0-9]+ s by itself, 2[0-9]{9} s now'
check "a program's words are in the log" 'petrel-init: broken: petrel-init only runs as PID 1'
check "a program is given up" 'petrel-init: broken: failed 5 times, giving up'
check "without programs it restarts" 'petrel-init: the interface does not work: restarting'
if [ "$(grep -cE 'petrel-init: broken: started as process' "$work/start.log")" != 5 ]; then
	echo "FAILED  a program is started five times"
	failed=1
fi

for name in plain start; do
	if [ "$failed" = 0 ]; then
		grep 'petrel-init: ' "$work/$name.log"
	else
		tail -n 150 "$work/$name.log"
	fi
done
exit "$failed"
