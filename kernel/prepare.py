# SPDX-License-Identifier: GPL-3.0-or-later
"""prepare.py KERNEL PINS ROOM: changes a checkout of op13_kernel_6.18 at test-102, for one build.

- Sources: the commits in PINS instead of each branch's latest.
- Room: a file of ROOM MiB of noise joins the files that are built into the kernel. PetrelOS puts its
  own files in their place later, and `petrel-image empty` takes the noise out before.
- Process namespaces, so that an Android system can run in a box with processes of its own.
- No AVB footer and no limit of 96 MB: this image is for `fastboot boot`, never for a partition.
"""

import sys
from pathlib import Path

kernel, pins, room = Path(sys.argv[1]), Path(sys.argv[2]).resolve(), int(sys.argv[3])


def change(name, edits):
    path = kernel / name
    text = path.read_text()
    for old, new in edits:
        if text.count(old) != 1:
            sys.exit(f"{name}: {old!r} is there {text.count(old)} times, not once")
        text = text.replace(old, new)
    path.write_text(text)


change("scripts/fetch.sh", [(
    "\tsha=$(resolve \"$2\" \"$3\" \"$4\")\n",
    f"\tsha=$(awk -v path=\"$1\" '$1 == path {{print $2}}' '{pins}')\n"
    "\t[ -n \"$sha\" ] || sha=$(resolve \"$2\" \"$3\" \"$4\")\n",
)])
layer = '(cd "$T/rd-full" && find lib k618_umh | sort'
change("scripts/build_bootimg.sh", [
    (layer, f'head -c {room}M /dev/urandom > "$T/rd-full/lib/petrel-room"\n{layer}'),
    ("BOOT_PART=$((96 * 1024 * 1024))", "BOOT_PART=$((256 * 1024 * 1024))"),
    ('avb_footer "$B/boot-full.img"\n', ""),
])
# Nothing the drivers see changes with it: `Module.symvers` stays the same.
change("tools/config_gki.sh", [("\t-d HWMON -d CORESIGHT ", "\t-e PID_NS -d HWMON -d CORESIGHT ")])
