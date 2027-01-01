#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Puts everything that petrel-gpu-demo and petrel-ui need on the phone into one directory, checks
# that it is complete, and prints the commands for the test. It never talks to a phone.
#
#   tools/package-gpu.sh <Turnip directory> <firmware directory or -> [output directory]
#
# The Turnip directory is what tools/build-turnip.sh makes. The firmware is Qualcomm's and may not
# be passed on: it stays on this PC and goes to the phone's memory only. "-" leaves it out.
#
# They load Turnip at run time, so unlike our other programs they are linked dynamically, with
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
	cargo build --locked --release -p petrel-gpu-demo -p petrel-ui --target $target

rm -rf "$out"
mkdir -p "$out"
programs=(petrel-gpu-demo petrel-ui)
for program in "${programs[@]}"; do cp "target/dynamic/$target/release/$program" "$out"; done
cp "$turnip"/*.so* "$out"
files=("${programs[@]}")
for file in "$turnip"/*.so*; do files+=("${file##*/}"); done
if [ "$firmware" != - ]; then
	# The names that the kernel driver has for Adreno 750 (gen70900).
	for file in gen70900_sqe.fw gmu_gen70900.bin gen70900_zap.mbn gen70900_aqe.fw; do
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
for file in "${programs[@]/#/$out/}" "$out"/*.so*; do
	list defined "$file"
done | LC_ALL=C sort -u > "$stubs/defined"
for file in "${programs[@]/#/$out/}" "$out"/*.so*; do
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
for program in "${programs[@]}"; do
	readelf -lW "$out/$program" | grep -F "interpreter: $place/$libc]" > /dev/null || {
		echo "$program asks for another loader" >&2
		bad=1
	}
done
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
cat /sys/class/kgsl/kgsl-3d0/max_pwrlevel
#    STOP here (restart) unless "modules gpu" ended with "GPU: at most 903 MHz" or less. PID 1 sets
#    that limit by itself, because the driver could not read the speed grade from the chip's fuse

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

# 6. The interface: first it moves by itself and is measured, then it is for your fingers
modules touch
run petrel-ui $driver seconds=33 play
run petrel-ui $driver seconds=120
dmesg

# 7. Back to Android
restart
END
