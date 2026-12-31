# Decision log

Newest first. Each entry says what was decided, why, and what it rests on.

## 2026-12-31: The GPU driver, and what it asks of the secure world and the fuses

**Proposed. The maintainer has to agree before the first test.** Checked in the driver's source (OnePlus's for this phone) and in test-102's binary. Nothing here ran on a phone.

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

**The fuse.** The driver reads its speed grade from a fuse (`speed_bin`), like the display driver. Here the stand-in for the fuse driver is not enough: the driver takes "not there yet" for an answer that may change, gives up, and is never tried again with success. There would be no `/dev/kgsl-3d0`, and no other harm.

So `petrel-image` changes the name that the module asks for (`@rename` in `boot/modules-phone.txt`, three bytes). The device tree has no fuse of that name, and the driver has an answer for that: speed grade 0. No fuse is read. The changed module loses its signature. This kernel is built to load unsigned modules.

With speed grade 0 the driver chooses the frequencies by the chip's product code. For codes 1 and 2 the highest is 1100 MHz, the same as in Android on the maintainer's phone. For any other code it is 1200 MHz, which that chip may not be made for. The first test has to look at `gpu_available_frequencies` before anything opens the GPU, and stop if it starts with more than 1100 MHz.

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
