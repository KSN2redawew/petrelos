// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws the interface with Vulkan. It does not open a device or show anything itself, so the phone
//! and a window on a PC use the same code.

mod gpu;
mod painter;
mod paper;
mod scene;
mod text;

pub use gpu::{Gpu, Renderer, SLOTS, Target, features};
pub use painter::{Align, Drop, Painter, Place};
pub use paper::{Land, Paper};
pub use scene::{Color, Light, Look, Photo, Rect, Scene, mix, rgb};
pub use text::{Face, Icon, Text};
