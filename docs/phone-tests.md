# Phone tests

What was tried on a phone, and what it showed. Newest first.

## 1. First boot, 2026-12-31

`fastboot boot` of the bring-up image, with `petrel.failsafe=180`.

- The bootloader accepted the image. The screen stayed on the bootloader's logo, as expected.
- The PC saw no USB device.
- The phone restarted into Android without a key press. Android's kernel started 185 seconds after the image left the bootloader. That fits PID 1's failsafe of 180 seconds plus the restart, so PID 1 very likely ran. There is no direct proof, because no log survived.
- Boot partitions and the active slot were the same before and after.

Likely causes, from the drivers' sources:

- **USB:** `dwc3-msm` creates the device controller only after it is given a role. PID 1 set the role once, right after loading modules, when the driver was probably still waiting for a supplier. It now waits for the driver.
- **Log:** the device tree has pstore map its memory cached, and the restart dropped what the caches still held. PID 1 now flushes them first.
