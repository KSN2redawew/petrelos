# Safety rules

PetrelOS runs on phones that people use every day. These rules protect their data and the phone. A change that weakens one needs the maintainer's explicit approval.

## Nothing is flashed

- Only `fastboot boot`. Never `fastboot flash`, `erase`, `format`, `set_active`, or relocking.
- OnePlus enforces anti-rollback protection since ColorOS 16.0.3. Installing older firmware can destroy the phone for good. Never "repair" a phone by flashing or with EDL tools.
- No writes to fuses (QFPROM), no `/dev/mem`, and no calls from our code to the secure world (QSEECOM, SMCInvoke).

## The phone's storage

1. **Storage drivers are not in the image.** [`boot/modules-deny.txt`](../boot/modules-deny.txt) lists them, and `petrel-image` refuses to build an image that has or needs one. Without a UFS driver the kernel cannot reach the flash.
2. **Any physical block device that does appear is set read-only** by PID 1 (`BLKROSET`), and gets no node in `/dev`.

The second rule alone is not enough. In Linux 6.18 the read-only flag stops programs, but for a write from inside the kernel `bio_check_ro()` (block/blk-core.c) only prints a warning.

Later milestones need firmware from the phone's partitions. They will need the storage driver, and a new decision about it.

## Touch controller firmware

The touch driver (`synaptics_tcm2`) updates the controller's firmware at startup when it finds a firmware file. PetrelOS must never offer it one: no `/odm/firmware/tp` in any firmware search path. Without the file the driver logs an error and uses what is on the controller.

## Patch level

Boot images carry no OS version or patch level. A level newer than the ROM's would move the keystore forward, and the stock `boot` could then no longer decrypt `/data`.
