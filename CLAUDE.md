# PetrelOS: notes for coding sessions

A mobile OS in Rust for the OnePlus 13. This file is public: nothing private goes in it. Private notes are in `CLAUDE.local.md` and `private/`, both gitignored.

## Commands

```sh
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
cargo build --release -p petrel-init --target aarch64-unknown-linux-musl --features dev
```

`docs/booting.md` has the image build.

## Rules

- `docs/safety.md` is binding. Never flash, erase, switch slots or relock. Only `fastboot boot`.
- Ask the maintainer before every phone reboot and before anything that changes state on the phone.
- Never commit serial numbers, IMEI, MAC addresses, device dumps, keys or proprietary firmware.
- Commits follow Conventional Commits and each one builds. Work on `dev`; `main` gets only what was tested on the phone. Never force-push.
- Record design decisions in `docs/decisions.md`.
- Say where something was verified: PC, QEMU or phone.

## Layout

- `crates/petrel-init`: PID 1. The `dev` feature adds the USB development channel.
- `crates/petrel-image`: puts PetrelOS into a prebuilt kernel `Image` and packs a boot image.
- `boot/`: which kernel modules an image has, and which it must never have.

## State

Milestone 0 (groundwork) is done except for the phone: `tools/qemu-test.sh` passes in CI with the test-102 kernel. The first phone test is in `docs/phone-tests.md`: no USB, no log, but the failsafe restart worked.

## Next

1. Milestone 1: second `fastboot boot`, with the USB fix, after the maintainer agrees. Record the slot state before and after.
