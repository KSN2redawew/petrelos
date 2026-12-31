// SPDX-License-Identifier: GPL-3.0-or-later
//! The motor's driver, through the kernel's force feedback interface (linux/input.h).

use std::io;
use std::os::fd::AsFd;
use std::time::Duration;

use evdev::{EventType, FFEffectCode, InputEvent};
use rustix::ioctl::{self, IntegerSetter, Updater, opcode};

use crate::Effect;

pub trait Motor {
    /// Starts an effect, and tells how long it takes.
    fn start(&mut self, effect: Effect) -> io::Result<Duration>;
    /// Ends whatever plays. Nothing playing is fine.
    fn stop(&mut self) -> io::Result<()>;
}

/// `struct ff_effect` for a 64-bit kernel.
#[repr(C)]
struct FfEffect {
    kind: u16,
    /// -1 asks for a new effect; the kernel writes its number here.
    id: i16,
    direction: u16,
    trigger: [u16; 2],
    /// Milliseconds.
    length: u16,
    delay: u16,
    /// The kernel's union, of which `waveform` is the largest member.
    data: FfPeriodic,
}

/// `struct ff_periodic_effect`. `struct ff_constant_effect` is a level and an envelope, which are
/// `waveform` and what follows it.
#[repr(C)]
struct FfPeriodic {
    waveform: u16,
    period: u16,
    magnitude: i16,
    offset: i16,
    phase: u16,
    envelope: [u16; 4],
    custom_len: u32,
    custom_data: *mut i16,
}

// EVIOCSFF and EVIOCRMFF contain the size.
const _: () = assert!(size_of::<FfEffect>() == 48 && size_of::<FfPeriodic>() == 32);

const UPLOAD: ioctl::Opcode = opcode::write::<FfEffect>(b'E', 0x80);
const ERASE: ioctl::Opcode = opcode::write::<i32>(b'E', 0x81);

/// Added to the driver's own time limit, which only matters if this program hangs.
const MARGIN: Duration = Duration::from_millis(200);

pub struct Device {
    device: evdev::Device,
    playing: Option<i16>,
}

impl Device {
    pub fn open() -> io::Result<Self> {
        for (_, device) in evdev::enumerate() {
            // Game controllers vibrate too, but have no waveforms of their own.
            let has = |found: &evdev::AttributeSetRef<FFEffectCode>| {
                found.contains(FFEffectCode::FF_CONSTANT) && found.contains(FFEffectCode::FF_CUSTOM)
            };
            if device.supported_ff().is_some_and(has) {
                return Ok(Self {
                    device,
                    playing: None,
                });
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "there is no vibration motor",
        ))
    }

    fn upload(&mut self, effect: &mut FfEffect) -> io::Result<()> {
        // SAFETY: EVIOCSFF reads a `struct ff_effect` and writes its number back. The waveform that
        // `custom_data` may point to is as long as `custom_len` says, and outlives the call.
        unsafe { ioctl::ioctl(self.device.as_fd(), Updater::<UPLOAD, _>::new(effect))? };
        self.playing = Some(effect.id);
        Ok(())
    }
}

impl Motor for Device {
    fn start(&mut self, effect: Effect) -> io::Result<Duration> {
        // The driver has one set of registers for all effects.
        self.stop()?;
        // The waveform's number; the driver answers with its length in seconds and milliseconds.
        let mut custom = [0i16; 3];
        let mut request = match effect {
            Effect::Waveform { id, strength } => {
                custom[0] = id;
                waveform(&mut custom, strength)
            }
            Effect::Constant { time, strength } => constant(time + MARGIN, strength),
        };
        self.upload(&mut request)?;
        let play = InputEvent::new(EventType::FORCEFEEDBACK.0, request.id as u16, 1);
        self.device.send_events(&[play])?;
        Ok(match effect {
            Effect::Waveform { .. } => played(custom),
            Effect::Constant { time, .. } => time,
        })
    }

    fn stop(&mut self) -> io::Result<()> {
        let Some(id) = self.playing.take() else {
            return Ok(());
        };
        // Only this stops the motor: the driver ignores a play event with the value 0.
        // SAFETY: EVIOCRMFF takes the effect's number itself, not a pointer.
        let erase = unsafe { IntegerSetter::<ERASE>::new_usize(id as usize) };
        // SAFETY: as above; it does not touch this program's memory.
        unsafe { ioctl::ioctl(self.device.as_fd(), erase)? };
        Ok(())
    }
}

fn request(kind: FFEffectCode, data: FfPeriodic, length: Duration) -> FfEffect {
    FfEffect {
        kind: kind.0,
        id: -1,
        direction: 0,
        trigger: [0; 2],
        length: u16::try_from(length.as_millis()).unwrap_or(u16::MAX),
        delay: 0,
        data,
    }
}

const NOTHING: FfPeriodic = FfPeriodic {
    waveform: 0,
    period: 0,
    magnitude: 0,
    offset: 0,
    phase: 0,
    envelope: [0; 4],
    custom_len: 0,
    custom_data: std::ptr::null_mut(),
};

fn constant(length: Duration, strength: i16) -> FfEffect {
    let data = FfPeriodic {
        waveform: strength as u16, // the constant effect's level is in the same place
        ..NOTHING
    };
    request(FFEffectCode::FF_CONSTANT, data, length)
}

fn waveform(custom: &mut [i16; 3], strength: i16) -> FfEffect {
    let data = FfPeriodic {
        waveform: FFEffectCode::FF_CUSTOM.0,
        magnitude: strength,
        custom_len: size_of_val(custom) as u32, // in bytes for this driver
        custom_data: custom.as_mut_ptr(),
        ..NOTHING
    };
    request(FFEffectCode::FF_PERIODIC, data, Duration::ZERO)
}

/// How long to wait before the effect is taken away again. Not more than its longest waveform
/// should need, whatever the driver says.
fn played([_, seconds, millis]: [i16; 3]) -> Duration {
    let part = |value: i16| u64::try_from(value).unwrap_or(0);
    let time = Duration::from_millis(part(seconds) * 1000 + part(millis));
    // The motor starts a little after the call.
    (time + Duration::from_millis(10)).min(Duration::from_millis(500))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kernels_numbers() {
        assert_eq!((UPLOAD, ERASE), (0x4030_4580, 0x4004_4581));
        assert_eq!(std::mem::offset_of!(FfEffect, data), 16);
        assert_eq!(std::mem::offset_of!(FfPeriodic, custom_data), 24);
    }

    #[test]
    fn requests() {
        let buzz = constant(Duration::from_millis(1200), 0x3fff);
        assert_eq!((buzz.kind, buzz.id, buzz.length), (0x52, -1, 1200));
        assert_eq!(buzz.data.waveform, 0x3fff);
        let tap = waveform(&mut [2, 0, 0], 0x3000);
        assert_eq!((tap.kind, tap.data.waveform), (0x51, 0x5d));
        assert_eq!((tap.data.magnitude, tap.data.custom_len), (0x3000, 6));
    }

    #[test]
    fn waits_for_the_waveform_but_not_for_nonsense() {
        assert_eq!(played([0, 0, 31]), Duration::from_millis(41));
        assert_eq!(played([0, 20, 0]), Duration::from_millis(500));
        assert_eq!(played([0, -1, -1]), Duration::from_millis(10));
    }
}
