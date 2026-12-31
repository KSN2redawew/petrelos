# Phone tests

What was tried on a phone, and what it showed. Newest first.

## 10. Wi-Fi works, 2027-01-01

The Wi-Fi drivers from the image, loaded by hand; `/sys/kernel/cnss/recovery` set to 1 first; firmware over the cable.

- **The chip became ready.** Calibration took 8.28 seconds (8.27 in Android). New since test 9: the trace settings `qdss_trace_config_v2.cfg`, recovery, and `qrtr-mhi` before `cnss2`. The settings file is the likely reason, but they were not tried one by one. The chip did not need `tmel_peach_20.elf`.
- **The maintainer joined their network on the phone**, in Settings. The scans found 14 to 20 networks. Our own handshake and DHCP worked with a real access point.
- **Internet:** a program bound to `wlan0` looked up `example.com` and loaded its page, 888 bytes in 0.84 seconds.
- **The bootloader ignores the ramdisk of an image given to `fastboot boot`.** It passed the phone's own two, 21244 kB as always. So there was no battery level at first. With its firmware sent over the cable, the audio processor started 176 seconds after its first try, without a restart.
- The address is a generic one: the driver asks the modem for the real one, for 11 seconds at every start, and the modem is off.
- When the driver put the unused chip to sleep, the kernel logged warnings in `__netif_napi_del_locked`. Nothing else came of them.
- `/etc` did not exist, so the name servers were not saved. Fixed.

## 9. The Wi-Fi chip, 2027-01-01

An image with the Wi-Fi drivers and without the battery. The firmware came over the cable.

- 17 modules loaded without an error. The chip answered on PCIe, took its firmware and introduced itself.
- **`qrtr-mhi` was missing from the list.** The chip's firmware talks to its driver through it. Loaded by hand, the two connected at once.
- **The firmware never became ready.** In Android its calibration takes about 8 seconds. Here nothing came for over a minute, on both attempts, so there was no network device. Android differs in at least three ways: it offers the chip `tmel_peach_20.elf` (which the chip refuses there), it sends the trace settings `qdss_trace_config_v2.cfg`, and it runs `cnss-daemon`. Which one matters is open.
- **The phone restarted by itself after about four minutes.** No log survived. The likely cause: `cnss2` panics when the firmware is late, unless `/sys/kernel/cnss/recovery` is 1, which it is in Android. The time fits.
- Boot partitions and slot were unchanged.

## 8. The same without a vibration, 2026-12-31

- Apps open without a vibration now, as the maintainer wanted. The Test app still has it.
- The audio processor started, and the battery level showed.
- Pictures of the screen came over the cable, copied from the display's framebuffer.

## 7. An image that starts by itself, 2026-12-31

- PID 1 loaded the drivers and started the interface without a PC: the screen came on 1.9 seconds after the kernel started.
- With the battery's drivers in the image, it kept the modem, the compute processor and the one for wireless without a driver, and OnePlus's charger off. The audio processor started, and the battery level showed.
- With the GPU at 800 MHz or more, 0.3% of 7048 frames came late.

## 6. The new shell, battery, vibration and torch, 2026-12-31

The interface that only shows what works, and programs loaded over the cable for the rest.

- The audio processor took its firmware, and `petrel-power` asked it for the battery level.
- Vibration and both lights of the torch worked, also by the maintainer's own eyes and hands.
- **2.3% to 6.5% of the frames came late** at 660 MHz. The short runs of test 5 had not shown that. The lower limit is 800 MHz since then.
- Apps that were opened and closed very fast could leave another app on the screen. Fixed.

## 5. The GPU, and the first interface, 2026-12-31

An image with the `[gpu]` group and `petrel.failsafe=180`. Turnip and the firmware came from the PC into the phone's memory.

- The GPU started, and PID 1 limited it to 1100 MHz first. Pictures of 1440x3168 differed from the CPU's by at most 3 of 255.
- The display waited for the GPU's fences by itself, with linear and with compressed pictures.
- The interface ran and followed fingers.
- With the driver's own governor 36% to 60% of the frames came too late: it stayed at 222 MHz. At 660 MHz it was 0.28% in runs of 9 seconds. The interface now asks for that speed while something moves.
- The CPU needed 0.1 to 0.2 ms for a frame, and 2 ms at worst for 99% of them.
- At the GPU's first start its controller reported `HFI Error Received: 8 1345` once. Nothing visible followed. The cause is not known.
- The power key did nothing in this version, and most buttons were only pictures. Both are why the shell was written anew.
- Boot partitions and slot were unchanged.

## 4. Screen off and on, and touch, 2026-12-31

The same as test 3, with `debugcc-sun` in the display group and the stand-in for the fuse driver in PID 1. `petrel-demo` ran three times. The screen went off after each run and came back for the next.

| Run | Frames | Rate | Missed | Longest gap | Drawing, median | Drawing, 99% |
|:--|--:|--:|--:|--:|--:|--:|
| 120 Hz, changed parts only | 3032 | 121.3/s | 0 | 10.4 ms | 0.10 ms | 0.72 ms |
| 120 Hz, every pixel | 700 | 120.7/s | 0 | 10.4 ms | 0.82 ms | 1.12 ms |
| 60 Hz, changed parts only | 230 | 60.5/s | 0 | 18.3 ms | 0.05 ms | 0.07 ms |

- **Switching off and on works.** No failed transfers and no power domain errors. This confirms the cause found in test 3.
- **Touch works without Android's daemon**, through evdev, with up to ten fingers.
- The screen needs about 0.2 seconds to come back after it was off.
- Seen by the maintainer: colours in the right order, smooth motion in every run, and a dot under every finger, also in the corners.
- "Every pixel" copies a finished picture. It shows that the CPU can fill the screen in time, not that it can render a whole interface.
- Frame times are measured when the driver's message arrives, because the driver gives every frame the same time.
- Boot partitions and slot were unchanged.

## 3. First picture, 2026-12-31

Display and touch drivers loaded over USB, then `petrel-demo`.

- **The first run worked:** our picture on the panel at 1440x3168 and 120 Hz, 3032 frames in 25 seconds. Drawing took 0.03 ms per frame (median), because only the changed parts are redrawn.
- **Not at first, though:** the display's device waited for the fuse driver, which images leave out. The kernel does not give up on that after 10 seconds, as first thought. Binding the kernel's `simple-pm-bus` driver to the fuse controller by hand ended the wait: with a manual binding, that driver's probe function returns at once and touches no hardware. PID 1 now does this.
- **The second run stayed black.** The first run took over the screen from the bootloader; when it ended, the driver switched the panel off, with the error `mode2 entry failed` (the display's power domain did not shut down). After that, every command to the panel failed: `Command transfer failed`.
- Likely cause, not proven: the display clock controller was still held in its boot state (`sync_state() pending`), and the only driver missing for that, besides the display's own, was `debugcc-sun`. It is now in the display group.
- **Touch is not confirmed.** The driver starts only once the screen is on, which the demo did not expect, and it sleeps while the screen is off. The controller answered and noticed fingers.
- The PC's NetworkManager took its address off the USB link every 45 seconds, waiting for DHCP. See `docs/booting.md`.
- Restarting over USB worked. Boot partitions and slot were unchanged.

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
