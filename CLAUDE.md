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
- `crates/petrel-motion`: springs, finger speed and soft edges. No clock, no drawing.
- `crates/petrel-render`: draws with Vulkan. After changing a shader, run `tools/shaders.sh` and commit the `.spv` files.
- `crates/petrel-shell`: lock screen, home, app opening and controls.
- `crates/petrel-window`: the shell in a PC window. `cargo run --release -p petrel-window`, or `-- shot <dir>` for pictures at the phone's resolution.
- `crates/petrel-display`: the screen, through KMS. Shows memory drawn by the CPU, or the GPU's pictures.
- `crates/petrel-gpu`: opens Vulkan, and shares pictures and fences with the display.
- `crates/petrel-ui`: the shell on the phone's screen, with touch. `play` moves it by itself and measures.
- `crates/petrel-haptics`: short vibrations. Its test needs `/dev/uinput`: `cargo test -p petrel-haptics -- --ignored`.
- `crates/petrel-power`: what is known about the battery. A voltage is never turned into a level.
- `crates/petrel-torch`: the camera light. Whoever restarts the phone switches it off first.
- `crates/petrel-gpu-demo`: test program for the GPU. `tools/package-gpu.sh` packs it for the phone.
- `boot/`: which kernel modules an image has, and which it must never have.

## State

Milestones 0 to 2 are done: PID 1, the USB channel, the power key, the screen at 120 Hz and ten-finger touch all work on the phone, and storage stays out of reach. See `docs/phone-tests.md` for the numbers. `petrel-demo` is the test program.

## Next

Milestone 3, the system core: service manager, IPC, compositor and toolkit, on the PC and the phone. The maintainer chooses the visual direction from screenshots first.
