# PetrelOS

A mobile operating system for the OnePlus 13, with a userspace written from scratch in Rust. It is not an Android ROM, a Linux distribution, or a skin over either. The kernel is Linux.

Named after the petrel, a seabird that glides just above the waves.

**Status: early groundwork. It starts on the phone, talks to a PC over USB, and a test program draws on the screen and follows fingers. There is no user interface yet.**

| | State |
|:--|:--|
| Putting our own `/init` into a prebuilt 6.18 kernel | Works on the phone |
| `petrel-init` (PID 1) | Works on the phone ([tests](docs/phone-tests.md)) |
| USB development channel, power key | Works on the phone |
| Screen (1440x3168 at 120 Hz) and touch (ten fingers) | Works on the phone, with a test program |
| UI, apps | Not started |

## How it runs

`fastboot boot` loads one image into the phone's memory. Nothing is flashed, and restarting the phone brings Android back. See [docs/booting.md](docs/booting.md), and read [docs/safety.md](docs/safety.md) first.

## What is open and what is not

All code in this repository is free software. The kernel is [op13_kernel_6.18](https://github.com/palazik/op13_kernel_6.18), under GPL-2.0. The phone's own firmware (GPU, DSPs, modem, Wi-Fi, touch controller) is proprietary. PetrelOS does not include or distribute it.

## Building

With [rustup](https://rustup.rs):

```sh
cargo test --all-features
cargo build --release -p petrel-init --target aarch64-unknown-linux-musl --features dev
```

[docs/booting.md](docs/booting.md) explains how to make an image from that.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
