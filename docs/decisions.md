# Decision log

Newest first. Each entry says what was decided, why, and what it rests on.

## 2026-12-31: Images leave out the storage drivers

`BLKROSET` does not stop writes that come from kernel drivers (Linux 6.18, `bio_check_ro()`), and the vendor kernel has many OnePlus drivers. The UFS drivers are separate modules that USB, display, touch and GPU do not depend on, so bring-up images do without them.

## 2026-12-31: Our `/init` goes into the kernel's built-in initramfs, by editing `Image`

arm64 `Image` files are not compressed, so the built-in archive can be replaced in place: write the new one, then update the size stored after it. This takes seconds; building the kernel takes about 35 minutes. The archive is unpacked after the bootloader's ramdisks, so our `/init` replaces Android's.

The limit is that the new archive cannot be larger than the old one (25.4 MiB compressed). Leaving out unneeded drivers makes room.

Works in QEMU. Not tested on the phone yet.

## 2026-12-31: Touch without Android's daemon

On this phone Android runs `touchDaemon`, which computes touches from raw sensor frames with proprietary libraries. The driver's source shows that it switches the controller to raw frames only while a program has `/dev/tcm_hbp0` open. Otherwise the controller finds the fingers itself, and the driver reports them through evdev.

So PetrelOS uses evdev and never opens that device. If this turns out not to work on the phone, the alternative is our own finger detection on the raw frames (a 17 × 38 grid).

## 2026-12-31: A network link for development, not a serial port

A USB network interface with a fixed IPv6 link-local address needs no root or udev rules on the PC. The gadget has a serial port too, as a fallback.
