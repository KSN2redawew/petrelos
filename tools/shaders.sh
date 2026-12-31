#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Compiles the shaders to SPIR-V, next to their sources.
#
#   tools/shaders.sh           compile (needs glslangValidator and spirv-val)
#   tools/shaders.sh --check   check that the compiled files belong to the sources
#
# The compiled files are checked in, so that building PetrelOS needs no shader compiler. Compilers
# of different versions write different files, so the check goes by checksums.
set -euo pipefail
cd "$(dirname "$0")/.."
status=0
files() { find . -maxdepth 1 -type f -name "*.*" -printf "%f\n" | LC_ALL=C sort; } # with shared .glsl parts
for directory in crates/*/shaders; do
	if [ "${1:-}" = --check ]; then
		(cd "$directory" && sha256sum --quiet --strict -c SHA256SUMS) || status=1
		listed=$(sed 's/^[0-9a-f]*  //' "$directory/SHA256SUMS" | LC_ALL=C sort)
		there=$(cd "$directory" && files)
		if [ "$listed" != "$there" ]; then
			echo "$directory: files differ from SHA256SUMS; run tools/shaders.sh"
			status=1
		fi
		continue
	fi
	rm -f "$directory"/*.spv
	for source in "$directory"/*.frag "$directory"/*.vert; do
		glslangValidator --quiet -V -g0 --target-env vulkan1.3 -o "$source.spv" "$source"
		spirv-val --target-env vulkan1.3 "$source.spv"
	done
	(cd "$directory" && LC_ALL=C files | xargs -d "\n" sha256sum -- > SHA256SUMS)
done
exit "$status"
