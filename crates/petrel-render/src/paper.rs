// SPDX-License-Identifier: GPL-3.0-or-later
//! The wallpaper. Its light follows the time of day, so the phone looks different at noon than at
//! midnight.

use bytemuck::{Pod, Zeroable};

/// What there is to see.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Land {
    #[default]
    Swells,
    Mountains,
    Air,
}

/// The same layout as `Paper` in wallpaper.frag.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Paper([[f32; 4]; 8]);

/// How the light is at some hour.
struct Hour {
    hour: f32,
    /// The sky from above to the horizon, the land far and near, and the light on both.
    colors: [u32; 8],
    /// How strong the sun or the moon shines, how much of its disc is seen, and how many stars.
    sun: f32,
    disc: f32,
    stars: f32,
}

const HOURS: [Hour; 9] = [
    Hour {
        hour: 0.0,
        colors: [
            0x040812, 0x081428, 0x10253D, 0x1B3A54, 0x11293F, 0x030A14, 0x6F93B5, 0x1C4460,
        ],
        sun: 0.5,
        disc: 0.9,
        stars: 1.0,
    },
    Hour {
        hour: 4.6,
        colors: [
            0x060B1A, 0x101F3D, 0x274063, 0x54607C, 0x1B3350, 0x040C18, 0x92849F, 0x24476A,
        ],
        sun: 0.4,
        disc: 0.0,
        stars: 0.8,
    },
    Hour {
        hour: 6.2,
        colors: [
            0x16264A, 0x4B5E8E, 0xC08C9B, 0xF7B28A, 0x4A5F83, 0x0D1B31, 0xFFB890, 0x3F6188,
        ],
        sun: 1.1,
        disc: 0.0,
        stars: 0.12,
    },
    Hour {
        hour: 8.5,
        colors: [
            0x2E6C9C, 0x68A3C4, 0xB6D2D6, 0xF2E1C0, 0x4E8699, 0x0F3547, 0xFFE3B5, 0x3B8593,
        ],
        sun: 0.9,
        disc: 0.8,
        stars: 0.0,
    },
    Hour {
        hour: 13.0,
        colors: [
            0x1F6FA8, 0x4F9FCB, 0x9ACBDD, 0xD5E9E6, 0x3F8CA0, 0x0B3F52, 0xD8F3EC, 0x3D9BA3,
        ],
        sun: 0.6,
        disc: 0.9,
        stars: 0.0,
    },
    Hour {
        hour: 17.2,
        colors: [
            0x1A5578, 0x4A8798, 0xC3BD97, 0xF8CE8B, 0x3E7A82, 0x0A2E3C, 0xFFCE85, 0x35808A,
        ],
        sun: 1.1,
        disc: 0.6,
        stars: 0.0,
    },
    Hour {
        hour: 19.2,
        colors: [
            0x09202F, 0x1C5463, 0x7AA39E, 0xE3B380, 0x26636E, 0x041620, 0xFABD7A, 0x1F6673,
        ],
        sun: 1.0,
        disc: 0.0,
        stars: 0.05,
    },
    Hour {
        hour: 21.0,
        colors: [
            0x060E1C, 0x112B42, 0x2F5068, 0x74707E, 0x173A50, 0x030D16, 0xA88C93, 0x1D4C62,
        ],
        sun: 0.5,
        disc: 0.0,
        stars: 0.7,
    },
    Hour {
        hour: 24.0,
        colors: [
            0x040812, 0x081428, 0x10253D, 0x1B3A54, 0x11293F, 0x030A14, 0x6F93B5, 0x1C4460,
        ],
        sun: 0.5,
        disc: 0.9,
        stars: 1.0,
    },
];

impl Paper {
    /// `hour` is from 0 to 24. `drift` moves the land slowly along.
    pub fn at(hour: f32, land: Land, drift: f32) -> Self {
        let hour = hour.rem_euclid(24.0);
        let next = HOURS.iter().position(|h| h.hour > hour).unwrap_or(1).max(1);
        let (a, b) = (&HOURS[next - 1], &HOURS[next]);
        let t = (hour - a.hour) / (b.hour - a.hour);
        let t = t * t * (3.0 - 2.0 * t);
        let between = |a: f32, b: f32| a + (b - a) * t;
        let mut all: [[f32; 4]; 8] = std::array::from_fn(|i| {
            let (a, b) = (
                crate::scene::rgb(a.colors[i], 0.0),
                crate::scene::rgb(b.colors[i], 0.0),
            );
            std::array::from_fn(|c| between(a[c], b[c]))
        });
        let (x, y) = light(hour);
        all[0][3] = x;
        all[1][3] = y;
        all[2][3] = between(a.sun, b.sun);
        all[3][3] = between(a.stars, b.stars);
        all[4][3] = land as u8 as f32;
        all[5][3] = between(a.disc, b.disc);
        all[6][3] = drift;
        Self(all)
    }
}

/// Where the sun stands, or the moon at night: from the left and from the top.
fn light(hour: f32) -> (f32, f32) {
    // The sun is up from 6 to 19, and the moon from 20 to 5.
    let day = (hour - 6.0) / 13.0;
    let night = (hour + 24.0 - 20.0).rem_euclid(24.0) / 9.0;
    let along = if (0.0..=1.05).contains(&day) {
        day
    } else {
        night
    };
    let along = along.clamp(-0.1, 1.1);
    (
        0.10 + 0.72 * along,
        0.485 - 0.125 * (along * std::f32::consts::PI).sin().max(-0.2),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_has_no_jumps_where_the_light_is_seen() {
        let mut last = Paper::at(0.0, Land::Swells, 0.0);
        for minute in 1..=24 * 60 {
            let now = Paper::at(minute as f32 / 60.0, Land::Swells, 0.0);
            for (a, b) in last.0.iter().zip(&now.0) {
                for c in 0..3 {
                    assert!((a[c] - b[c]).abs() < 0.03, "at minute {minute}");
                }
            }
            // The disc may only change its place while it is hidden.
            if last.0[5][3] > 0.35 && now.0[5][3] > 0.35 {
                assert!((last.0[0][3] - now.0[0][3]).abs() < 0.02, "at {minute}");
            }
            last = now;
        }
        assert_eq!(
            Paper::at(24.0, Land::Air, 0.0),
            Paper::at(0.0, Land::Air, 0.0)
        );
    }
}
