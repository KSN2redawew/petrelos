# SPDX-License-Identifier: GPL-3.0-or-later
set -eu
cd "$(dirname "$0")"
mkdir -p build
javac --release 8 -Xlint:-options -g:none -d build android/*.java android/*/*.java test/*.java
d8 --lib "$(dirname "$(dirname "$(readlink -f "$(command -v javac)")")")" --classpath build --min-api 21 --output build build/test/*.class
python3 pack.py Sample Engine Calculator Counter Todo Stopwatch Target Countdown Files Unsupported Rows Pressure Workers Surface
