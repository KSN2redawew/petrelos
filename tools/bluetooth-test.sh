#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Uses pretended keyboards, mice and a game controller with the kernel's real Bluetooth: scan, all ways
# of pairing, input in both directions, coming back, keys that one side has lost. Then the same start
# as on the phone, with a pretended chip on a serial line.
#
# The controllers are pretended too (examples/pretend), so nothing here says how the phone's chip or a
# real device behaves.
#
# ONLY FOR A VIRTUAL MACHINE: it makes controllers and input devices. Needs root and /dev/pts. It
# stops where there is Bluetooth already.
#
#   cargo build -p petrel-bluetooth --all-targets
#   tools/bluetooth-test.sh <directory with petrel-bluetooth and examples/pretend>
set -uo pipefail
bin=$1
if [ -n "$(ls /sys/class/bluetooth 2> /dev/null)" ]; then
	echo "this machine has Bluetooth: not touching it"
	exit 1
fi
work=$(mktemp -d)
failed=0
ours=$work/ours
theirs=$work/theirs
seen=0
heard=0

# What is waited for has to come after the last step.
step() {
	seen=$(wc -l < "$ours")
	heard=$(wc -l < "$theirs")
}
us() { # us <command...>
	step
	echo "$*" >&3
}
them() { # them <command...>
	step
	echo "$*" >&4
}
wait_for() { # wait_for <description> <file> <lines to skip> <seconds> <pattern>
	local tries
	for ((tries = $4 * 10; tries > 0; tries--)); do
		if tail -n "+$(($3 + 1))" "$2" | grep -qE "$5"; then
			echo "ok      $1"
			return
		fi
		sleep 0.1
	done
	echo "FAILED  $1: no $5 in"
	tail -n "+$(($3 + 1))" "$2"
	failed=1
}
we_say() { wait_for "$1" "$ours" "$seen" "$2" "$3"; }
they_say() { wait_for "$1" "$theirs" "$heard" "$2" "$3"; }
never() { # never <description> <file> <lines to skip> <pattern>
	if tail -n "+$(($3 + 1))" "$2" | grep -E "$4"; then
		echo "FAILED  $1"
		failed=1
	else
		echo "ok      $1"
	fi
}
# The code to type on a device, from the last question.
code() { grep -oE 'type [0-9]+' "$ours" | tail -n 1 | cut -d ' ' -f 2; }

start_devices() { # start_devices <arguments...>
	: > "$theirs"
	mkfifo "$work/to-them"
	"$bin/examples/pretend" "$@" < "$work/to-them" > "$theirs" 2>&1 &
	devices=$!
	exec 4> "$work/to-them"
	rm "$work/to-them"
	heard=0
	they_say "the pretended devices are ready" 30 '^ready$'
}
start() { # start <arguments...>
	: > "$ours"
	mkfifo "$work/to-us"
	"$bin/petrel-bluetooth" "$@" run < "$work/to-us" > "$ours" 2>&1 &
	program=$!
	exec 3> "$work/to-us"
	rm "$work/to-us"
	seen=0
	we_say "Bluetooth is on" 30 '^power On$'
}
stop() {
	echo quit >&3
	exec 3>&-
	wait "$program"
}
works() { # works <name> <pattern of its input>
	they_say "$1 is an input device" 20 "^input $1: here"
	sleep 0.5
	them press "$1"
	they_say "$1 can be used" 10 "^input $1: $2"
}

modprobe -a hci_vhci hci_uart hidp uhid || exit 1
start_devices
"$bin/petrel-bluetooth" --controller 0 scan | tee "$work/scan"
for device in 'Keyboard, 4 bars: Keyboard' 'Mouse, 4 bars: Mouse' 'Controller, 4 bars: Gamepad' \
	'Keyboard, 4 bars: Old' 'Mouse, 3 bars: LowMouse|Mouse, 4 bars: LowMouse' \
	'Keyboard, 4 bars: LowKeys'; do
	if grep -qE "$device" "$work/scan"; then
		echo "ok      found: $device"
	else
		echo "FAILED  not found: $device"
		failed=1
	fi
done
never "a scan prints no addresses" "$work/scan" 0 '([0-9a-f]{2}:){5}'

start --controller 0
us scan
we_say "a scan ends" 30 '^scan is over$'

key='kind 1 code 30 value 1' # the letter A
us pair Mouse
we_say "Mouse needs no question" 30 'paired, connected: Mouse'
works Mouse 'kind 2 code 0 value 5'

us pair Keyboard
we_say "Keyboard wants a code" 20 'type [0-9]{6} on it'
them type Keyboard "$(code)"
we_say "Keyboard is paired and connected" 30 'paired, connected: Keyboard'
works Keyboard "$key"
them light Keyboard
they_say "its light goes on" 10 '^Keyboard: got \[a2, 01, 02\]'

us pair Gamepad
we_say "Gamepad shows a number" 20 'does it show [0-9]{6}'
they_say "it is the same number" 10 "shows $(grep -oE 'does it show [0-9]+' "$ours" | cut -d ' ' -f 4)$"
us yes
we_say "Gamepad is paired and connected" 30 'paired, connected: Gamepad'
works Gamepad 'kind 3 code 0 value 200'

us pair Old
we_say "Old wants a PIN" 20 'type [0-9]{6} on it'
them type Old 000
we_say "a wrong PIN is no pairing" 30 'problem NotPaired: Old'
us pair Old
we_say "Old wants a PIN again" 20 'type [0-9]{6} on it'
them type Old "$(code)"
we_say "Old is paired and connected" 30 'paired, connected: Old'
works Old "$key"

us pair LowMouse
we_say "LowMouse needs no question" 30 'paired, connected: LowMouse'
works LowMouse 'kind 2 code 0 value 5'

us pair LowKeys
we_say "LowKeys wants a code" 20 'type [0-9]{6} on it'
them type LowKeys 000000
we_say "a wrong code is no pairing" 30 'problem NotPaired: LowKeys'
us scan
we_say "it is found again" 30 '^scan is over$'
us pair LowKeys
we_say "LowKeys wants a code again" 20 'type [0-9]{6} on it'
us no
we_say "no ends it" 20 '^pairing is over$'
never "that is no problem" "$ours" "$seen" problem
sleep 3
us pair LowKeys
we_say "LowKeys wants a code once more" 20 'type [0-9]{6} on it'
them type LowKeys "$(code)"
we_say "LowKeys is paired and connected" 30 'paired, connected: LowKeys'
works LowKeys "$key"
them light LowKeys
they_say "its light goes on" 10 '^LowKeys: got \[02\]'

them leave Keyboard
they_say "a device that leaves is gone" 10 '^input Keyboard: gone'
them call Keyboard
we_say "Keyboard comes back by itself" 30 'paired, connected: Keyboard'
works Keyboard "$key"
them leave LowMouse
they_say "LowMouse is gone" 10 '^input LowMouse: gone'
we_say "LowMouse comes back by itself" 40 'paired, connected: LowMouse'
works LowMouse 'kind 2 code 0 value 5'

us disconnect Mouse
they_say "Mouse is disconnected" 10 '^input Mouse: gone'
them call Mouse
sleep 5
never "it does not come back unasked" "$theirs" "$heard" '^input Mouse: here'
us connect Mouse
we_say "it does when it is asked" 30 'paired, connected: Mouse'
works Mouse 'kind 2 code 0 value 5'
us disconnect LowMouse
they_say "LowMouse is disconnected" 10 '^input LowMouse: gone'
sleep 8
never "it does not come back unasked" "$theirs" "$heard" '^input LowMouse: here'
us connect LowMouse
we_say "it does when it is asked" 40 'paired, connected: LowMouse'

us off
we_say "off" 20 '^power Off$'
they_say "no input is left" 10 '^input Keyboard: gone'
us on
we_say "on again" 20 '^power On$'
us connect Keyboard
we_say "the keys are still good" 30 'paired, connected: Keyboard'
works Keyboard "$key"
we_say "Low Energy comes back too" 40 'paired, connected: LowKeys'

them forget Gamepad
sleep 1
us connect Gamepad
we_say "a device that has forgotten us" 30 'problem Forgotten: Gamepad'
us forget Gamepad
sleep 1
us scan
we_say "forgotten here too" 30 '^scan is over$'
us pair Gamepad
we_say "it can be paired again" 20 'does it show [0-9]{6}'
us no
we_say "but not if the user says no" 20 '^pairing is over$'
sleep 3
us pair Gamepad
we_say "or the user changes their mind" 20 'does it show [0-9]{6}'
us yes
we_say "and then it is there" 30 'paired, connected: Gamepad'

them away Mouse
sleep 1
us connect Mouse
we_say "a device that is not there" 40 'problem NoAnswer: Mouse'
stop
never "no addresses in the log" "$ours" 0 '([0-9a-f]{2}:){5}'
cp "$ours" "$work/first"
cp "$theirs" "$work/first-theirs"
kill "$devices"
wait "$devices" 2> /dev/null
exec 4>&-

# From here on the chip has to get its program first.
start_devices chip
port=$(sed -n 's/^port //p' "$theirs")
mkdir "$work/files"
"$bin/examples/pretend" files "$work/files"
start --power none --port "$port" --files "$work/files"
we_say "it was the chip" 1 'chip 0x401e0100'
us scan
we_say "the chip can scan" 30 '^scan is over$'
us pair Mouse
we_say "and pair" 30 'paired, connected: Mouse'
works Mouse 'kind 2 code 0 value 5'
us off
they_say "off means that the line is closed" 20 '^chip: closed$'
us on
we_say "the chip starts again" 30 '^power On$'
us connect Mouse
we_say "with the same address and keys" 30 'paired, connected: Mouse'
works Mouse 'kind 2 code 0 value 5'
stop
if [ -z "$(ls /sys/class/bluetooth | grep -vE '^hci[0-5](:|$)')" ]; then
	echo "ok      nothing of the chip is left"
else
	echo "FAILED  something of the chip is left"
	failed=1
fi
kill "$devices"
if grep -h '^air:' "$work/first-theirs" "$theirs" | sort | uniq -c; then
	echo "(commands that the pretended controllers refused)"
fi
exit "$failed"
