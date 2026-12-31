# Decision log

Newest first. Each entry says what was decided, why, and what it rests on.

## 2026-12-31: Only what works is shown

The first shell had placeholders: chats, a song, Wi-Fi. The maintainer tried it on the phone and did not want any of that. So nothing is shown that is not real. There is no battery level yet, because the phone's charging firmware is not running in PetrelOS.

Settings last until PetrelOS restarts, as nothing is written to the phone's storage. The time comes from the PC that starts PetrelOS: the phone's own clock only counts from an unknown start.

## 2026-12-31: The GPU keeps at least 650 MHz while something moves

First run on the phone (OnePlus 13, 1440x3168 at 120 Hz, `petrel-ui play`). The driver's own governor stayed at 222 MHz, although the GPU was busy for three quarters of the time:

| Slowest step allowed | Missed frames | GPU time, median and 99% |
|:--|--:|:--|
| 160 MHz (the driver's choice) | 44.60% | 9.4 ms, 18.7 ms |
| 389 MHz | 31.81% | 5.4 ms, 11.0 ms |
| 525 MHz | 29.07% | 4.0 ms, 8.1 ms |
| 660 MHz | 0.28% | 5.9 ms, 6.5 ms |
| 832 MHz | 0.28% | 4.7 ms, 5.2 ms |

These were runs of 9 seconds, the first one 17. `petrel-ui` sets the lower limit when a finger comes down or something moves, and lets go half a second after both ended.

The fences between GPU and display work with Qualcomm's `input_fence`. The driver offered 1100 MHz at most, the same as in Android.

## 2026-12-31: Our own renderer, shared by the phone and a PC window

`petrel-render` draws everything with Vulkan: rounded shapes, text, icons, and glass that blurs what is behind it. Shapes are computed for each pixel, so they stay sharp at any size and can flow into each other. It is given a device and a target image, and knows nothing about windows or screens. `petrel-shell` holds the interface and `petrel-window` shows it on a PC.

Libraries do the parts that are not ours to reinvent: HarfRust shapes text, Skrifa reads the font, Kurbo handles paths, and winit opens the PC window. The font is Archivo, under the SIL Open Font License.

Movement comes from springs with an exact solution (`petrel-motion`), so it is the same at any frame rate and can be interrupted at any time. When nothing moves, nothing is drawn.

The look is still a proposal.

## 2026-12-31: Pictures go from the GPU to the display without a copy

`petrel-gpu` draws into three dma-bufs, and `petrel-display` shows them. The GPU's driver allocates them, because Turnip can export its memory but the display's cannot be drawn to by every GPU. The display waits for the GPU by itself, with a fence, so the CPU can sleep.

**On the phone the fence needs Qualcomm's property.** Atomic KMS has `IN_FENCE_FD` for this. `msm_drm` of test-102 has that property too, but its function for reading fences (`msm_dma_resv_get_excl`) always returns nothing, so it would show unfinished pictures without any error. Its own property, `input_fence`, works according to the source. `petrel-display` prefers it where it exists. Tested on the phone; the demo's `wait` option lets the CPU wait instead.

**Compressed pictures (UBWC)** are used only if both drivers list the same layout. The phone's display takes them with red as the first byte (`XB24`, `AB24`), not in the order that the screen's plain pictures have (`XR24`).

## 2026-12-31: Programs that use the GPU are linked dynamically

Turnip is loaded at run time, and a static musl program cannot do that. `tools/package-gpu.sh` links such programs with the musl that comes with Turnip. All other programs stay static. Rust's unwinder is linked in, so `libgcc_s` is not needed.

There is no Vulkan loader on the phone: `petrel-gpu` opens the driver file itself, through the interface that the loader uses.

Shaders are checked in as SPIR-V next to their sources, with checksums, so building needs no shader compiler. `tools/shaders.sh` makes them.

## 2026-12-31: The GPU driver, and what it asks of the secure world and the fuses

Agreed by the maintainer, and tested on the phone. Checked in the driver's source (OnePlus's for this phone) and in test-102's binary.

The `[gpu]` group adds three modules: `msm_kgsl`, and `msm_performance` and `msm_sysstats`, which it needs. None is on the deny list.

The driver calls the secure world by itself, as it does in Android:

| When | Call | What for |
|:--|:--|:--|
| the module loads | `kgsl_set_smmu_aperture`, `set_smmu_lpac_aperture` | lets the GPU switch between the programs' page tables |
| the module loads | `iommu_set_secure_vmid` | names the owner of the memory context for protected video |
| the module loads | `dcvs_init_v2`, `dcvs_init_ca_v2` | gives the frequency governor its table |
| while it draws | `dcvs_update_v2`, `dcvs_reset` | asks for the next GPU frequency |
| a program opens the GPU | `kgsl_init_regs` | switches on current and temperature limits, each time the GPU's controller starts |
| the first time only | `pas_init_image`, `pas_mem_setup`, `pas_auth_and_reset` | has the signature of `gen80000_zap.mbn` checked, so that the GPU can leave its secure mode |

Memory is handed to protected owners (`hyp_assign`) only for protected content, which PetrelOS does not ask for. No call writes a fuse. The GPU stays off, and no firmware is read, until a program opens `/dev/kgsl-3d0`.

**The fuse.** The driver reads its speed grade from a fuse (`speed_bin`), like the display driver. Here the stand-in for the fuse driver is not enough: the kernel's answer is "not there yet", and the driver then puts its start off, again and again. There would be no `/dev/kgsl-3d0`, and no other harm.

So `petrel-image` changes the name that the module asks for (`@rename` in `boot/modules-phone.txt`, three bytes). The device tree has no fuse of that name, and the driver has an answer for that: speed grade 0. No fuse is read. The changed module loses its signature. This kernel is built to load unsigned modules.

With speed grade 0 the driver chooses the frequencies by the chip's product code. For codes 1 and 2 the highest is 1100 MHz, the same as in Android on the maintainer's phone. For codes 0 and 3 it is 1200 MHz, which that chip may not be made for. So PID 1 limits the driver to 1100 MHz right after loading it, before anything can switch the GPU on, and reads the limit back. If that fails, it removes `/dev/kgsl-3d0`, and the GPU stays off.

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
