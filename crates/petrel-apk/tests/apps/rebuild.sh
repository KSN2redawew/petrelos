# SPDX-License-Identifier: GPL-3.0-or-later
set -eu
cd "$(dirname "$0")"
mkdir -p build
javac --release 8 -g:none -d build test/*.java
d8 --min-api 21 --output build build/test/*.class
python3 pack.py Engine
