#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Draws with a Vulkan driver of this machine, into memory and on a virtual screen (vkms), and
# checks imported pictures and fences with vgem. Needs root. Mesa's software driver (lavapipe) is
# enough. It leaves real screens alone.
#
#   tools/gpu-test.sh <directory with petrel-gpu-demo and examples/images>
set -euo pipefail
bin=$1
mountpoint -q /sys/kernel/debug || mount -t debugfs debugfs /sys/kernel/debug
log=$(mktemp)
trap 'rm -f "$log"' EXIT
failed=0
run() { # run <description> <pattern> <command...>
	local what=$1 pattern=$2
	shift 2
	echo "--- $*"
	if "$@" > "$log" 2>&1 && grep -qE "$pattern" "$log"; then
		tail -n 12 "$log"
		echo "ok      $what"
	else
		cat "$log"
		echo "FAILED  $what"
		failed=1
	fi
}
demo=$bin/petrel-gpu-demo
run "imported pictures and fences" "one picture only" "$bin/examples/images"
run "every pixel is right" "^ok: offscreen" "$demo" offscreen size=720x1584
run "the other order of colours" "^ok: offscreen" "$demo" offscreen size=333x777 format=XB24
few=(virtual seconds=3 shapes=20 blur=2)
run "frames on the screen, with fences" "^[1-9][0-9]* frames shown" "$demo" show "${few[@]}"
run "frames on the screen, without" "^[1-9][0-9]* frames shown" "$demo" show "${few[@]}" wait
run "the interface, moving by itself" "^[1-9][0-9]* frames while moving" "$bin/petrel-ui" virtual play seconds=9 hertz=60
# It rises out of the dark first, and then must stop drawing.
run "the interface at rest draws nothing" "^at rest for ([2-9]|[1-9][0-9])\." "$bin/petrel-ui" virtual seconds=8 hertz=60
# systemd would switch this machine off when it sees the key.
press=("$bin/examples/finger" 10 power)
if [ -d /run/systemd/system ]; then
	press=(systemd-inhibit --what=handle-power-key --who=gpu-test --why="tests the power key" "${press[@]}")
fi
there() { # Waits until there is an input device with this name.
	for _ in {1..50}; do
		grep -q "$1" /proc/bus/input/devices && return
		sleep 0.1
	done
}
"${press[@]}" > /dev/null &
there "petrel test key"
run "the power key switches the screen off and on" "^screen off" "$bin/petrel-ui" virtual seconds=8 hertz=60
if [ "$(grep -cE '^screen (on|off)$' "$log")" != 3 ]; then echo "FAILED  screen on, off, on"; failed=1; fi
wait
"$bin/examples/finger" 9 both > /dev/null &
there "petrel test key"
run "power and volume down save a picture" "^screenshot: /home/Pictures/Screenshot" "$bin/petrel-ui" virtual seconds=8 hertz=60
if grep -q "^screen off" "$log"; then echo "FAILED  the screen stays on"; failed=1; fi
wait
"$bin/examples/finger" 9 desk > /dev/null &
run "a mouse and a keyboard from outside" "^input: a mouse" "$bin/petrel-ui" virtual seconds=7 hertz=60
if ! grep -q "^input: a keyboard" "$log"; then echo "FAILED  the keyboard"; failed=1; fi
wait
exit "$failed"
