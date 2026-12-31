// SPDX-License-Identifier: GPL-3.0-or-later
//! Bluetooth: so far only the start of the phone's chip.

mod address;
pub mod chip;
#[allow(dead_code)] // the sockets are for what comes next
mod sys;
