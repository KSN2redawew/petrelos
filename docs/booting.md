# Booting

Read [safety.md](safety.md) first. The bootloader must already be unlocked. Unlocking erases the phone.

## Making an image

1. Get `Image` from the AnyKernel3 zip of kernel release [test-102](https://github.com/palazik/op13_kernel_6.18/releases/tag/test-102). Do not flash the zip.
2. Build `petrel-init`, then:

```sh
cargo run --release -p petrel-image -- build \
    --kernel Image \
    --init target/aarch64-unknown-linux-musl/release/petrel-init \
    --modules boot/modules-bringup.txt --deny boot/modules-deny.txt \
    --cmdline "petrel.failsafe=180" \
    --out out/petrel-boot.img
```

The kernel release has its drivers built in as an initramfs, which it unpacks after the phone's own ramdisks. `petrel-image` replaces that archive inside `Image` with PetrelOS and the drivers it needs, so no kernel build is necessary.

## Starting it

```sh
adb reboot bootloader
fastboot getvar current-slot
fastboot boot out/petrel-boot.img
```

The bring-up image draws nothing. Expect the bootloader's logo, or a black screen.

## Getting back to Android

Any of these restarts into Android, since nothing was flashed:

- Hold **Power** for about a second and a half, once PetrelOS runs.
- Wait: with `petrel.failsafe=180`, PetrelOS restarts after three minutes unless somebody connects.
- If it hangs, hold **Power + Volume Up** until the screen goes dark and the logo returns.

If Android does not come back, stop and report what is on the screen. Do not flash anything.

## The development channel

Images built with the `dev` feature are a USB network adapter to the PC. It gives root to anyone with the cable, so releases must not have it.

```sh
nc fe80::50:45ff:fe54:5201%<interface> 7770
```

`help` lists the commands. `put` and `run` start new programs without a restart.
