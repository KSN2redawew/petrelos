#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Puts everything that petrel-gpu-demo needs on the phone into one directory, checks that it is
# complete, and prints the commands for the test. It never talks to a phone.
#
#   tools/package-gpu.sh <Turnip directory> <firmware directory or -> [output directory]
#
# The Turnip directory is what tools/build-turnip.sh makes. The firmware is Qualcomm's and may not
# be passed on: it stays on this PC and goes to the phone's memory only. "-" leaves it out.
#
# The demo loads Turnip at run time, so unlike our other programs it is linked dynamically, with
# the C library that comes with Turnip. All files lie in /run/dev, where the dev channel puts them.
set -euo pipefail
turnip=$(realpath "$1")
firmware=$2
[ "$firmware" = - ] || firmware=$(realpath "$firmware")
cd "$(dirname "$0")/.."
out=$(realpath -m "${3:-out/gpu}")
target=aarch64-unknown-linux-musl
place=/run/dev
libc=ld-musl-aarch64.so.1

# What the linker shall find: for -lc the C library that will be there, for -lgcc_s Rust's own copy
# of the unwinder, linked in, and for -ldl nothing, as musl has that in its C library.
stubs=$(mktemp -d)
trap 'rm -rf "$stubs"' EXIT
cp "$turnip/$libc" "$stubs/libc.so"
cp "$(rustc --print target-libdir --target $target)/self-contained/libunwind.a" "$stubs/libgcc_s.a"
printf '!<arch>\n' > "$stubs/libdl.a"

# This replaces the flags in .cargo/config.toml, which are for static programs.
flags=(-C target-feature=-crt-static -C link-self-contained=yes -C linker-flavor=ld.lld
	-L "native=$stubs" -C "link-arg=--dynamic-linker=$place/$libc" -C "link-arg=-rpath=$place")
CARGO_ENCODED_RUSTFLAGS=$(IFS=$'\x1f'; echo "${flags[*]}") CARGO_TARGET_DIR=target/dynamic \
	cargo build --locked --release -p petrel-gpu-demo --target $target

rm -rf "$out"
mkdir -p "$out"
cp "target/dynamic/$target/release/petrel-gpu-demo" "$out"
cp "$turnip"/*.so* "$out"
files=(petrel-gpu-demo)
for file in "$turnip"/*.so*; do files+=("${file##*/}"); done
if [ "$firmware" != - ]; then
	# The names that the kernel driver has for chip 0x44050001.
	for file in gen80000_sqe.fw gen80000_gmu.bin gen80000_zap.mbn gen80000_aqe.fw; do
		cp "$firmware/$file" "$out"
		files+=("$file")
	done
fi

# Every library that is asked for is there, and has every function.
list() { # list <defined|undefined> <file>: names from the table of dynamic symbols
	readelf -W --dyn-syms "$2" | awk -v want="$1" '
		$5 == "WEAK" && $7 == "UND" { next }
		$7 == "UND" ? want == "undefined" : want == "defined" {
			if ($1 ~ /^[0-9]+:$/ && $8 != "") { sub(/@.*/, "", $8); print $8 }
		}' | LC_ALL=C sort -u
}
bad=0
for file in "$out/petrel-gpu-demo" "$out"/*.so*; do
	list defined "$file"
done | LC_ALL=C sort -u > "$stubs/defined"
for file in "$out/petrel-gpu-demo" "$out"/*.so*; do
	for library in $(readelf -dW "$file" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p'); do
		# musl's loader takes any name that begins with "libc." for itself.
		if [[ $library != libc.* && ! -e $out/$library ]]; then
			echo "${file##*/} needs $library, which is not there" >&2
			bad=1
		fi
	done
	list undefined "$file" > "$stubs/undefined"
	missing=$(LC_ALL=C comm -23 "$stubs/undefined" "$stubs/defined")
	if [ -n "$missing" ]; then
		echo "${file##*/} needs functions that no library has:" $missing >&2
		bad=1
	fi
done
readelf -lW "$out/petrel-gpu-demo" | grep -qF "interpreter: $place/$libc]" || {
	echo "petrel-gpu-demo asks for another loader" >&2
	bad=1
}
[ "$bad" = 0 ] || exit 1

driver=driver=$place/libvulkan_freedreno.so
echo
echo "Complete: $out"
echo
echo "For the dev channel, one connection for each line; \"put\" is followed by the file's bytes."
echo "Go on only if a step went well. Nothing here writes to the phone's storage."
echo
echo "# 1. The files"
for file in "${files[@]}"; do echo "put $file $(stat -c %s "$out/$file")"; done
cat <<END

# 2. The drivers. The GPU's shares modules with the display's, so that comes first
modules display
modules gpu
dmesg
ls /sys/class/kgsl/kgsl-3d0
cat /sys/class/kgsl/kgsl-3d0/gpu_available_frequencies
#    STOP here (restart) if the largest number is above 1100000000: the driver then uses the table
#    of a faster chip, because it could not read this one's fuse

# 3. The firmware's place, and the first use of the GPU: only now is it started
write /sys/module/firmware_class/parameters/path $place
run petrel-gpu-demo info $driver
dmesg

# 4. Into memory, compared with the CPU; without tiles, then with them
run petrel-gpu-demo offscreen $driver size=256x256 shapes=20 sysmem
run petrel-gpu-demo offscreen $driver sysmem
run petrel-gpu-demo offscreen $driver
run petrel-gpu-demo offscreen $driver compressed format=XB24 sysmem
run petrel-gpu-demo offscreen $driver compressed format=XB24
dmesg

# 5. On the screen: first the CPU waits for the GPU, then the display does
run petrel-gpu-demo show $driver seconds=5 sysmem wait
run petrel-gpu-demo show $driver seconds=5 sysmem
run petrel-gpu-demo show $driver seconds=20
run petrel-gpu-demo show $driver seconds=20 compressed format=XB24
dmesg

# 6. Back to Android
restart
END
