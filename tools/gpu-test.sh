#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Draws with a Vulkan driver of this machine, into memory and on a virtual screen (vkms), and
# checks imported pictures and fences with vgem. Needs root. Mesa's software driver (lavapipe) is
# enough. Not for a machine with a screen of its own: the demo takes any screen it finds.
#
#   tools/gpu-test.sh <directory with petrel-gpu-demo and examples/images>
set -euo pipefail
bin=$1
for status in /sys/class/drm/card*-*/status; do
	if [[ $status != *Virtual* && $(cat "$status") == connected ]]; then
		echo "$status: there is a real screen; not running" >&2
		exit 1
	fi
done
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
few=(any seconds=3 shapes=20 blur=2)
run "frames on the screen, with fences" "^[1-9][0-9]* frames shown" "$demo" show "${few[@]}"
run "frames on the screen, without" "^[1-9][0-9]* frames shown" "$demo" show "${few[@]}" wait
run "the interface, moving by itself" "^[1-9][0-9]* frames while moving" "$bin/petrel-ui" any play seconds=9 hertz=60
run "the interface at rest draws nothing" "^[0-2] frames while moving" "$bin/petrel-ui" any seconds=3 hertz=60
exit "$failed"
