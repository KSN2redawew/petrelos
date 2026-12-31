#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Joins a network of two simulated radios (mac80211_hwsim): scan, handshake, address, a
# wrong password, an access point that goes away and comes back, a hidden and an open network.
# Not covered: new keys while connected. wpa_supplicant as the access point ignored both
# group_rekey and wpa_ptk_rekey, so only the unit tests check that.
#
# ONLY FOR A VIRTUAL MACHINE: it takes over wlan0, /etc/resolv.conf and the clock. Needs root, iw,
# iproute2, ping, wpa_supplicant (as the access point), dnsmasq and Python (as the time server). It
# stops where there is Wi-Fi already.
#
#   tools/wifi-test.sh <directory with petrel-wifi>
set -uo pipefail
bin=$1/petrel-wifi
if [ -n "$(ls /sys/class/ieee80211 2> /dev/null)" ]; then
	echo "this machine has Wi-Fi: not touching it"
	exit 1
fi
work=$(mktemp -d)
password='correct horse'
failed=0
started=0
check() { # check <description> <command...>
	local what=$1
	shift
	if "$@" > "$work/check" 2>&1; then
		echo "ok      $what"
	else
		echo "FAILED  $what"
		cat "$work/check"
		failed=1
	fi
}
# Waits until a file has a line, at most so many seconds.
line() { # line <seconds> <file> <pattern>
	local tries
	for ((tries = $1 * 10; tries > 0; tries--)); do
		grep -qE "$3" "$2" && return
		sleep 0.1
	done
	cat "$2"
	return 1
}
count() { # count <seconds> <file> <pattern> <how often>
	local tries
	for ((tries = $1 * 10; tries > 0; tries--)); do
		[ "$(grep -cE "$3" "$2")" -ge "$4" ] && return
		sleep 0.1
	done
	cat "$2"
	return 1
}
has() { # has <pattern> <command...>
	local pattern=$1
	shift
	"$@" | grep -E "$pattern"
}
fails() { ! "$@"; }
ap() { ip netns exec ap "$@"; }

access_point() { # access_point <name> <lines of the network block>
	cat > "$work/$1.conf" <<- END
		network={
			ssid="$1"
			mode=2
			frequency=2412
			$2
		}
	END
	ap wpa_supplicant -i wlan1 -c "$work/$1.conf" -f "$work/ap.log" -P "$work/ap.pid" -B > /dev/null
	count 10 "$work/ap.log" AP-ENABLED $((++started))
}
stop_access_point() {
	kill "$(cat "$work/ap.pid")"
	while [ -e "$work/ap.pid" ]; do sleep 0.1; done
}
join() { # join <log> <name> <password>
	"$bin" join "$2" <<< "$3" > "$1" 2>&1 &
	joined=$!
}
leave() {
	kill -TERM "$joined"
	wait "$joined"
}

modprobe mac80211_hwsim radios=2 || exit 1
sleep 1
ip netns add ap
iw phy phy1 set netns name ap
ap ip link set lo up
ap ip address add 10.9.0.1/24 dev wlan1
wpa2="key_mgmt=WPA-PSK
proto=RSN
pairwise=CCMP
group=CCMP
psk=\"$password\""
access_point Petrel "$wpa2"
ap ip link set wlan1 up
ap dnsmasq --user=root --no-daemon --conf-file=/dev/null --no-resolv --no-hosts --address=/time.cloudflare.com/10.9.0.1 --interface=wlan1 --bind-dynamic \
	--dhcp-range=10.9.0.50,10.9.0.99,2m --dhcp-option=6,10.9.0.1 --dhcp-leasefile="$work/leases" \
	--log-dhcp > "$work/dnsmasq.log" 2>&1 &
sleep 1

"$bin" scan 2>&1 | tee "$work/scan"
check "the scan finds it" grep -qE '2412 MHz +-[0-9]+ dBm +Personal +Petrel$' "$work/scan"

echo "before" > /etc/resolv.conf
join "$work/right" Petrel "$password"
check "the right password joins" line 20 "$work/right" '^joined Petrel, 4 bars, address 10\.9\.0\.'
check "an address of our own" fails has 'link/ether 02:00:00:00:00:00' ip link show wlan0
check "ping" ping -c 3 -i 0.2 -W 2 10.9.0.1
check "the route" has 'default via 10.9.0.1' ip route
check "the name server" grep -q '^nameserver 10.9.0.1$' /etc/resolv.conf
"$bin" status | tee "$work/status"
check "status" grep -q '^network Petrel$' "$work/status"
echo 0 > /proc/sys/net/ipv4/icmp_echo_ignore_broadcasts
# An ARP request to all is protected with the group key.
check "a broadcast" ap ping -b -c 3 -i 0.2 -W 2 10.9.0.255 -I wlan1
ap iw dev wlan1 station dump | grep -E 'authorized|MFP'
sleep 60 # half of the lease
check "the address was renewed" count 15 "$work/dnsmasq.log" 'DHCPACK' 2

stop_access_point
check "it notices that the access point is gone" count 20 "$work/right" '^joining Petrel$' 2
sleep 5
check "no address while it is gone" fails has 10.9.0 ip address show wlan0
access_point Petrel "$wpa2"
check "it comes back" count 45 "$work/right" '^joined Petrel' 2
check "ping again" ping -c 3 -i 0.2 -W 2 10.9.0.1
leave
check "no address after leaving" fails has 10.9.0 ip address show wlan0
check "the name servers are as before" grep -qx before /etc/resolv.conf
cat "$work/right"

join "$work/wrong" Petrel "wrong horse"
check "a wrong password is recognised" line 20 "$work/wrong" '^problem: WrongPassword$'
wait "$joined"
join "$work/missing" Nowhere "$password"
check "a network that is not there" line 60 "$work/missing" '^problem: NoAnswer$'
wait "$joined"
stop_access_point

access_point Newer "key_mgmt=WPA-PSK-SHA256
proto=RSN
pairwise=CCMP
group=CCMP
ieee80211w=2
psk=\"$password\""
join "$work/newer" Newer "$password"
check "PSK-SHA256 with protected management frames" line 30 "$work/newer" '^joined Newer'
check "ping there" ping -c 3 -i 0.2 -W 2 10.9.0.1
ap iw dev wlan1 station dump | grep -E 'authorized|MFP'
leave
stop_access_point

access_point Hidden "$wpa2
ignore_broadcast_ssid=1"
join "$work/hidden" Hidden "$password"
check "a hidden network" line 30 "$work/hidden" '^joined Hidden'
leave
stop_access_point

access_point Cafe "key_mgmt=NONE"
join "$work/unsafe" Cafe "$password"
check "a password is not for an open network" line 60 "$work/unsafe" '^problem: Failed.*not protected'
wait "$joined"
# A time server that lives in 2030. Only at the end: here the DHCP server has the same clock, and
# would think that all its addresses ran out.
ap python3 -I -c '
import socket, struct
server = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
server.bind(("10.9.0.1", 123))
while True:
    question, sender = server.recvfrom(100)
    answer = bytes([0x24, 2]) + bytes(22) + question[40:48] + bytes(8)
    server.sendto(answer + struct.pack(">II", 1893456000 + 2208988800, 0), sender)
' &
join "$work/open" Cafe ""
check "an open network" line 30 "$work/open" '^joined Cafe'
check "ping there" ping -c 3 -i 0.2 -W 2 10.9.0.1
check "the clock is set" line 10 "$work/open" 'time: set by time.cloudflare.com'
check "it is 2030" has 2030 date -u

rmmod mac80211_hwsim
check "the device vanishes" line 10 "$work/open" '^joining Cafe$'
sleep 1
check "it is still running" kill -0 "$joined"
leave
check "nothing secret in the logs" fails grep -riE 'horse' "$work/right" "$work/wrong" "$work/newer"
exit "$failed"
