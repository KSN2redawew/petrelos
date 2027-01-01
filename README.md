# PetrelOS

A mobile operating system for the OnePlus Ace 5 / 13R (`giulia`, SM8650), with a userspace written from scratch in Rust. It is not an Android ROM, a Linux distribution, or a skin over either. The kernel is Linux.

Maintainer: KSN522

Named after the petrel, a seabird that glides just above the waves.

![The interface at different hours, with recent apps, notes and settings](docs/pictures/interface.webp)

**Status: early. It starts on the phone, and its interface runs there, drawn by the GPU and moved by your fingers. It is not a phone you can use yet: no calls or sound, and nothing is kept after a restart.**

| | State |
|:--|:--|
| Putting our own `/init` into a prebuilt 6.18 kernel | Works on the phone |
| `petrel-init` (PID 1), USB development channel | Works on the phone ([tests](docs/phone-tests.md)) |
| Screen (1264x2780 at 120 Hz) and touch (ten fingers) | Ported from OnePlus 13 |
| Drawing with the GPU, through Mesa's Turnip | Works on the phone |
| Lock screen, home, recent apps, controls, power menu | An earlier version ran on the phone, this one on a PC |
| Clock, Notes, Draw, Files, Calendar, Calculator, Monitor, Settings, and a game | Work on a PC |
| Starting the interface without a PC | Works in QEMU |
| Vibration, torch, battery level | Work on the phone |
| Volume keys, and screenshots with power and volume down | Work in a virtual machine |
| Simple Android apps (`.apk`), run by our own code and installed from Files | Some work on a PC ([which](crates/petrel-apk/README.md)) |
| Wi-Fi with WPA2 | Works on the phone when a PC starts it. Starting by itself is written, not tested there |
| A kernel with room for all of this (same source and configuration) | Starts in QEMU |
| Bluetooth for keyboards, mice and game controllers | Written, with its pages in the settings. Tested only with pretended devices in a virtual machine |
| Sound, calls, storage | Not there yet |

To try the interface on a Linux PC with Vulkan: `cargo run --release -p petrel-window`.

## On your OnePlus Ace 5 / 13R

The phone's firmware may not be passed on, so there is no finished image to download. The [kit](kit/README.txt) makes one instead: a program for Linux or Windows copies the firmware from your own phone, which must run Android with root, and puts it together with the rest. It only reads from the phone.

The kit comes from the [Kit workflow](https://github.com/KSN2redawew/petrelos/actions/workflows/kit.yml). Its program was tested against a copy of one phone's files, not yet on a phone.

## How it runs

`fastboot boot` loads one image into the phone's memory. Nothing is flashed, and restarting the phone brings Android back. See [docs/booting.md](docs/booting.md), and read [docs/safety.md](docs/safety.md) first.

## What is open and what is not

All code in this repository is free software. The Ace 5 / 13R port uses Linux 6.18 built from `ace5-k618` (upstream base: [op13_kernel_6.18](https://github.com/palazik/op13_kernel_6.18), under GPL-2.0). The phone's own firmware (GPU, DSPs, modem, Wi-Fi, touch controller) is proprietary. PetrelOS does not include or distribute it.

## Building

With [rustup](https://rustup.rs):

```sh
cargo test --all-features
cargo build --release -p petrel-init --target aarch64-unknown-linux-musl --features dev
```

[docs/booting.md](docs/booting.md) explains how to make an image from that.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
