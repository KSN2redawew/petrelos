# The kernel PetrelOS uses

[op13_kernel_6.18](https://github.com/palazik/op13_kernel_6.18), release test-102 (GPL-2.0), built again without changes to its code. Process namespaces are switched on (`CONFIG_PID_NS`), which an Android system in a box needs. The file layer inside the kernel has more room, because PetrelOS puts its programs, drivers and firmware there.

`.github/workflows/kernel.yml` builds it. `prepare.py` changes a checkout for that one build, and `pins.txt` has the source commits of the original.

The result is for `fastboot boot` only. It is larger than the `boot` partition and has no AVB footer.
