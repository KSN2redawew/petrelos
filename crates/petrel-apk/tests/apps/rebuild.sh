# SPDX-License-Identifier: GPL-3.0-or-later
set -eu
cd "$(dirname "$0")"
mkdir -p build
javac --release 8 -Xlint:-options -g:none -d build android/*/*.java test/*.java
d8 --classpath build --min-api 21 --output build build/test/*.class
python3 pack.py Engine Calculator Counter Todo Stopwatch Target
