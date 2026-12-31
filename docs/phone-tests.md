# Phone tests

What was tried on a phone, and what it showed. Newest first.

## 2. USB, storage and power key, 2026-12-31

The same image with the USB fix from test 1, and `petrel.failsafe=60`.

- The PC was connected to PetrelOS 5.5 seconds after the image started. The gadget was configured 1.9 seconds into the kernel's boot.
- All 119 modules loaded, in 0.75 seconds. The kernel reports failed loads as successes in this build, but its log showed no driver errors.
- No physical block devices: the phone's storage was out of reach.
- KernelSU started and changed nothing we noticed.
- The USB driver was not ready when module loading ended, and was 0.1 seconds later. That confirms the cause found in test 1.
- Uploading a program and running it took about 0.1 seconds, at about 36 MB/s for large files.
- Holding the power key restarted the phone into Android. Boot partitions and slot were unchanged.

Correction to test 1: this kernel puts pstore's memory at `0xbffdbf000`, the stock kernel at `0x880000000`. So Android cannot show our log, whatever the caches do. Whether the next PetrelOS boot can is not tested.

## 1. First boot, 2026-12-31

`fastboot boot` of the bring-up image, with `petrel.failsafe=180`.

- The bootloader accepted the image. The screen stayed on the bootloader's logo, as expected.
- The PC saw no USB device.
- The phone restarted into Android without a key press. Android's kernel started 185 seconds after the image left the bootloader. That fits PID 1's failsafe of 180 seconds plus the restart, so PID 1 very likely ran. There is no direct proof, because no log survived.
- Boot partitions and the active slot were the same before and after.

Likely causes, from the drivers' sources:

- **USB:** `dwc3-msm` creates the device controller only after it is given a role. PID 1 set the role once, right after loading modules, when the driver was probably still waiting for a supplier. It now waits for the driver.
- **Log:** the device tree has pstore map its memory cached, and the restart dropped what the caches still held. PID 1 now flushes them first.
