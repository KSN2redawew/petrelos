#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Compiles the shaders. The results are in the repository, so a normal build doesn't need glslang.
#   tools/shaders.sh          compile
#   tools/shaders.sh check    fail if a shader does not compile
set -eu
cd "$(dirname "$0")/../crates/petrel-render/shaders"
for source in *.vert *.frag; do
	out=$source.spv
	[ "${1:-}" = check ] && out=/dev/null
	glslangValidator --quiet -V --target-env vulkan1.3 -g0 "$source" -o "$out"
done
