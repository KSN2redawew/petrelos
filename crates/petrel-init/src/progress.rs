// SPDX-License-Identifier: GPL-3.0-or-later
//! How far start-up has come.
//!
//! The failsafe restarts later the further it got, by `STEP` per stage. So a phone that shows
//! nothing and answers on no port still tells where it stopped: by the time until it restarts.

use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use crate::log::log;

const STEP: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy)]
#[repr(u8)]
pub enum Stage {
    LoadingModules = 0,
    #[cfg(feature = "dev")]
    WaitingForUsbDriver = 1,
    #[cfg(feature = "dev")]
    WaitingForUsbController = 2,
    #[cfg(feature = "dev")]
    SettingUpUsb = 3,
    #[cfg(feature = "dev")]
    WaitingForPc = 4,
    Ready = 5,
}

static STAGE: AtomicU8 = AtomicU8::new(Stage::LoadingModules as u8);

pub fn reached(stage: Stage) {
    log!("stage {}: {stage:?}", stage as u8);
    STAGE.store(stage as u8, Ordering::Relaxed);
}

pub fn failsafe_delay(base: Duration) -> Duration {
    base + STEP * u32::from(STAGE.load(Ordering::Relaxed))
}
