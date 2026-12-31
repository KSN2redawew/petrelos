#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds Turnip, Mesa's Vulkan driver for Adreno GPUs, for PetrelOS. Runs in an aarch64 Alpine
# container (see .github/workflows/mesa.yml), because PetrelOS uses musl too.
#
#   tools/build-turnip.sh <output directory>
set -eu
version=26.3.3
sha256=36d5dd6f96244ceb3ab27e93cd20da63c8c57800151d032955d4d7adc81df025
out=$(mkdir -p "$1" && cd "$1" && pwd)

apk add -q --no-progress bison build-base curl expat-dev flex glslang libarchive-dev libdrm-dev \
	libxml2-dev linux-headers meson patchelf py3-mako py3-packaging py3-yaml xz zlib-dev

cd /tmp
curl -fsSL --retry 5 -O "https://archive.mesa3d.org/mesa-$version.tar.xz"
echo "$sha256  mesa-$version.tar.xz" | sha256sum -c
tar xf "mesa-$version.tar.xz"
cd "mesa-$version"

# KGSL is Qualcomm's own kernel interface. The phone's kernel has it instead of the upstream one.
meson setup build --wrap-mode=nodownload --buildtype=release --strip -Db_ndebug=true \
	-Dvulkan-drivers=freedreno -Dfreedreno-kmds=kgsl -Dgallium-drivers= -Dplatforms= \
	-Dopengl=false -Dgles1=disabled -Dgles2=disabled -Degl=disabled -Dgbm=disabled -Dglx=disabled \
	-Dllvm=disabled -Dzstd=disabled -Dvideo-codecs= \
	-Dc_link_args=-static-libgcc -Dcpp_link_args="-static-libgcc -static-libstdc++"
ninja -C build src/freedreno/vulkan/libvulkan_freedreno.so

cp build/src/freedreno/vulkan/libvulkan_freedreno.so "$out"
strip "$out/libvulkan_freedreno.so"
# The driver, and every library it needs, down to the C library.
cp /lib/ld-musl-aarch64.so.1 "$out"
for library in $(patchelf --print-needed "$out/libvulkan_freedreno.so"); do
	case $library in libc.musl-*) continue ;; esac
	cp -L "/usr/lib/$library" "$out" 2>/dev/null || cp -L "/lib/$library" "$out"
done
patchelf --print-needed "$out/libvulkan_freedreno.so"
grep -a -o -m1 'Adreno (TM) 830' "$out/libvulkan_freedreno.so" | head -n 1
ls -l "$out"
