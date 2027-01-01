#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Makes an image with a finished kit, from a pretended phone with made-up firmware. No phone is needed.
#
#   tools/kit-test.sh <unpacked kit> <petrel-image>
set -euo pipefail
kit=$(realpath "$1")
tool=$(realpath "$2")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
phone=$work/phone

make() { # make <folder> <file>...
	mkdir -p "$phone/$1"
	for file in "${@:2}"; do echo "made up: $file" > "$phone/$1/$file"; done
}
make vendor/firmware gen70900_{sqe.fw,zap.mbn,aqe.fw} gmu_gen70900.bin not-wanted.bin
make vendor/firmware_mnt/image adsp.mdt adsp.b{00,01,54} adsp_dtb.mdt adsp_dtb.b00 modem.mdt
make vendor/firmware_mnt/image/kiwi amss20.bin phy_ucode20.elf qdss_trace_config_v2.cfg Data20.msc kiwi_sec.dat
make odm/etc/wifi/kiwi bdwlan.elf bdwlan.b0i regdb.bin
make vendor/etc/wifi/kiwi_v2 WCNSS_qcom_cfg.ini
make vendor/bt_firmware/image hmtbtfw20.tlv hmtnv20.bin hmtnv20.b20
mkdir -p "$phone/proc/device-tree" "$phone/sys/class/rtc/rtc0"
printf 'Qualcomm Technologies, Inc. Pineapple MTP,giulia\0' > "$phone/proc/device-tree/model"
echo 1700000 > "$phone/sys/class/rtc/rtc0/since_epoch"

cat > "$work/adb" <<END
#!/bin/bash
echo "\$*" >> "$work/asked"
if [ "\$1" = get-state ]; then echo device; exit; fi
[ "\$1" = exec-out ] || exit 1
command=\${2#su -c \'}
command=\${command%\'}
if [ "\$command" = "id -u" ]; then echo 0; exit; fi
exec bash -c "\$(sed -E 's#(^| )/(vendor|odm|sys|proc)#\1$phone/\2#g' <<< "\$command")"
END
chmod +x "$work/adb"

"$kit/petrelos" mine --adb "$work/adb" --out "$work/petrelos.img" | tee "$work/words"
[ "$(grep -c ': in it$' "$work/words")" = 3 ]
python3 - "$work" <<'END'
import struct, sys
image = open(sys.argv[1] + "/petrelos.img", "rb").read()
assert image[:8] == b"ANDROID!" and image[16:20] == bytes(4), "no patch level"
assert b"petrel.failsafe=180 petrel.clock=" in image[44:1580]
assert b"op13_hold_reboot=0" in image[44:1580]
size, = struct.unpack_from("<I", image, 8)
open(sys.argv[1] + "/Image", "wb").write(image[4096:4096 + size])
END
"$tool" inspect --kernel "$work/Image" > "$work/list"
for file in petrel-ui gen70900_zap.mbn gmu_gen70900.bin adsp.b54 kiwi/amss20.bin kiwi/bdwlan.elf kiwi/bdwlan.b0i wlan/WCNSS_qcom_cfg.ini bt/hmtnv20.b20; do
	grep -q " petrel/system/$file\$" "$work/list" || { echo "$file is not in the image" >&2; exit 1; }
done
# Nothing that was not asked for.
if grep -E 'modem|not-wanted|kiwi_sec' "$work/list"; then exit 1; fi
# It only reads: nothing else was asked of the phone.
if grep -vE "^(get-state|exec-out su -c '(id -u|date \+%z|cat /[a-z0-9/_-]+|cd /[a-z0-9/_]+ && tar -chf - [a-zA-Z0-9 ._*-]+ 2>/dev/null; true)')\$" "$work/asked"; then
	echo "these commands are not for reading" >&2
	exit 1
fi

# Another phone is refused.
echo 'Pineapple MTP,other' > "$phone/proc/device-tree/model"
if "$kit/petrelos" mine --adb "$work/adb" --out "$work/other.img" 2> "$work/why" || [ -e "$work/other.img" ]; then
	echo "it made an image for another phone" >&2
	exit 1
fi
grep -q 'not a OnePlus Ace 5' "$work/why"
echo "the kit works"
