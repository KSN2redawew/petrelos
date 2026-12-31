# Decision log

Newest first. Each entry says what was decided, why, and what it rests on.

## 2026-12-31: Our own renderer, shared by the phone and a PC window

`petrel-render` draws everything with Vulkan: rounded shapes, text, icons, and glass that blurs what is behind it. Shapes are computed for each pixel, so they stay sharp at any size and can flow into each other. It is given a device and a target image, and knows nothing about windows or screens. `petrel-shell` holds the interface and `petrel-window` shows it on a PC.

Libraries do the parts that are not ours to reinvent: HarfRust shapes text, Skrifa reads the font, Kurbo handles paths, and winit opens the PC window. The font is Archivo, under the SIL Open Font License.

Movement comes from springs with an exact solution (`petrel-motion`), so it is the same at any frame rate and can be interrupted at any time. When nothing moves, nothing is drawn.

The look is still a proposal.

## 2026-12-31: The interface is drawn by the GPU, through Mesa's Turnip

The maintainer wants the GPU from the start, for blur, shadows and large animations. This moves the GPU milestone before the compositor.

Mesa lists the Adreno 830 with this phone's chip ID (`0x44050001`), for the KGSL kernel driver that the phone's kernel has. `tools/build-turnip.sh` builds it against musl in CI. Not tested on the phone yet. Others report rendering errors on this GPU with tiled rendering (GMEM); `TU_DEBUG=sysmem` turns that off.

The GPU needs firmware from the phone's `vendor` partition. Images have no storage drivers, so during development the PC sends the firmware over USB. The kernel driver has the secure world check one of these files (`gen80000_zap.mbn`) before the GPU starts, as it does in Android.

## 2026-12-31: The display driver brings secure-world modules along

`msm_drm` does not load without `hdcp_qseecom_dlkm`, `smcinvoke_dlkm` and `qseecom_proxy`. The maintainer approved them after this check of the driver's source and of test-102's binaries:

- HDCP is copy protection for external displays. For the built-in panel the driver only allocates its data structures; the calls into the secure world start when a DisplayPort screen is connected.
- The driver's one direct call (`qcom_scm_mem_protect_sd_ctrl`) switches to protected content, which PetrelOS never asks for.
- The driver also reads a fuse, for an optional feature. PetrelOS leaves the fuse driver out, and the display driver then turns that feature off. The kernel would wait for the missing driver forever, so PID 1 binds a driver that does nothing to the fuse controller (`simple-pm-bus`, by `driver_override`).

`oplus_bsp_fw_update`, which the touch driver needs, only loads a firmware file for it. No image has one, so the driver has nothing to write to the touch controller.

## 2026-12-31: Display and touch drivers load on request

They are the drivers most likely to hang, so they are groups of their own in `boot/modules-phone.txt`. The phone first starts with USB, and the log can be read while they load.

## 2026-12-31: Images leave out the storage drivers

`BLKROSET` does not stop writes that come from kernel drivers (Linux 6.18, `bio_check_ro()`), and the vendor kernel has many OnePlus drivers. The UFS drivers are separate modules that USB, display, touch and GPU do not depend on, so bring-up images do without them.

## 2026-12-31: Our `/init` goes into the kernel's built-in initramfs, by editing `Image`

arm64 `Image` files are not compressed, so the built-in archive can be replaced in place: write the new one, then update the size stored after it. This takes seconds; building the kernel takes about 35 minutes. The archive is unpacked after the bootloader's ramdisks, so our `/init` replaces Android's.

The limit is that the new archive cannot be larger than the old one (25.4 MiB compressed). Leaving out unneeded drivers makes room.

Works on the phone.

## 2026-12-31: Touch without Android's daemon

On this phone Android runs `touchDaemon`, which computes touches from raw sensor frames with proprietary libraries. The driver's source shows that it switches the controller to raw frames only while a program has `/dev/tcm_hbp0` open. Otherwise the controller finds the fingers itself, and the driver reports them through evdev.

So PetrelOS uses evdev and never opens that device. Works on the phone, with ten fingers.

## 2026-12-31: A network link for development, not a serial port

A USB network interface with a fixed IPv6 link-local address needs no root or udev rules on the PC. The gadget has a serial port too, as a fallback.
