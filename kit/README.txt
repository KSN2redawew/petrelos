PetrelOS for the OnePlus Ace 5 / 13R
===================================
Maintainer: KSN522

This kit makes a PetrelOS image for YOUR phone. The firmware of the chips (graphics, Wi-Fi, Bluetooth,
battery) belongs to Qualcomm and OnePlus, so nobody may put it on the internet. The program copies it
from your own phone instead.

PetrelOS is an early experiment: no calls, no mobile data, no sound, and everything in it is gone after
a restart. It runs from memory. It does not write to your phone's storage, and Android stays as it is.

You need
  - a OnePlus Ace 5 / 13R (giulia) with Android running, an unlocked bootloader and root (Magisk, KernelSU or similar).
    Unlocking erases a phone. If yours is locked, do not unlock it just for this.
  - a PC with Linux or Windows, a USB cable, and Android's platform-tools (adb and fastboot).

Making the image
  1. Unpack the whole kit. Windows: put it into the platform-tools folder, or have adb in the PATH.
  2. Optional: put .apk files into the "apps" folder. They will be in Downloads. Only small, simple apps
     work.
  3. Connect the phone and allow USB debugging. Open a terminal in this folder and run
         Linux:    ./petrelos
         Windows:  .\petrelos.exe
     Allow root for the shell if the phone asks. Nothing on the phone changes.
  4. You get petrelos.img. It has your phone's firmware in it, so do not share it. Share this kit.

Starting it
         adb reboot bootloader
         fastboot boot petrelos.img

  Only "fastboot boot". Never flash the image, and never flash firmware to "repair" anything: the
  OnePlus Ace 5 / 13R has anti-rollback protection, and older firmware can break it for good.

Back to Android
  Hold Power for half a second and choose Restart. If it hangs, hold Power and Volume Up until the logo
  comes back. If nobody touches the screen, it goes back by itself after a few minutes.

Source code: https://github.com/KSN2redawew/petrelos (GPL-3.0-or-later)
Kernel:      Ace 5 Linux 6.18 (`ace5-k618`, GPL-2.0)
In kit/system: Mesa's Turnip and expat (MIT), musl (MIT), zlib (zlib license)
There is no warranty.
