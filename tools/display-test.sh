#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs petrel-demo on a virtual screen (vkms) with a virtual finger (uinput). Needs sudo.
#
#   tools/display-test.sh <directory with petrel-demo and examples/finger>
set -euo pipefail
bin=$1
log=$(mktemp)
trap 'rm -f "$log"' EXIT

sudo "$bin/examples/finger" 14 &
sleep 1
failed=0
check() { # check <description> <pattern>
	if grep -qE "$2" "$log"; then echo "ok      $1"; else echo "FAILED  $1"; failed=1; fi
}
for mode in "" full; do
	# shellcheck disable=SC2086
	sudo "$bin/petrel-demo" 5 120 virtual $mode > "$log" 2>&1 || { echo "FAILED  exit status"; failed=1; }
	echo "--- petrel-demo $mode"
	cat "$log"
	check "frames reach the screen" '^[1-9][0-9]{2,} frames shown'
	check "the finger is seen" '^1 finger\(s\): \[Finger'
done
wait
exit "$failed"
