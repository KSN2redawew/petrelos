// SPDX-License-Identifier: GPL-3.0-or-later
//! Icons, drawn for PetrelOS on a 24 by 24 grid.

use petrel_render::Icon;

const fn line(line: &'static str) -> Icon {
    Icon { line, solid: "" }
}

pub const CLOCK: Icon = line("M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18zM12 7.500V12l3 2");
pub const MOON: Icon =
    line("M20 14.700A8.300 8.300 0 0 1 9.300 4a8.300 8.300 0 1 0 10.700 10.700z");
pub const SUN: Icon = line(
    "M12 8a4 4 0 1 0 0 8a4 4 0 1 0 0-8zM12 2.700v1.600M12 19.700v1.600M2.700 12h1.600M19.700 12h1.600M5.400 5.400l1.100 1.100M17.500 17.500l1.100 1.100M5.400 18.600l1.100-1.100M17.500 6.500l1.100-1.100",
);
pub const CALCULATOR: Icon = line(
    "M8 3h8a2.500 2.500 0 0 1 2.500 2.500v13a2.500 2.500 0 0 1-2.500 2.500H8a2.500 2.500 0 0 1-2.500-2.500v-13A2.500 2.500 0 0 1 8 3zM9 7.200h6M9 12h.4M14.600 12h.4M9 16.500h.4M14.600 16.500h.4",
);
pub const SETTINGS: Icon = line(
    "M9 7a2.600 2.600 0 1 1-5.200 0A2.600 2.600 0 0 1 9 7zM20.200 17a2.600 2.600 0 1 1-5.200 0a2.600 2.600 0 0 1 5.200 0zM9 7h11M4 17h11",
);
pub const BACK: Icon = line("M14.500 5.500 8 12l6.500 6.500");
pub const FORWARD: Icon = line("M9.500 5.500 16 12l-6.500 6.500");
pub const EYE: Icon = line(
    "M2.800 12c2.500-4.300 5.500-6.500 9.200-6.500s6.700 2.200 9.200 6.500c-2.500 4.300-5.500 6.500-9.200 6.500S5.300 16.300 2.800 12zM12 9.300a2.700 2.700 0 1 0 0 5.400a2.700 2.700 0 1 0 0-5.400",
);
pub const PULSE: Icon = line("M3 12h4l2.700-6.500 4.600 13L17 12h4");
pub const HOURGLASS: Icon = line(
    "M7 3.500h10M7 20.500h10M8 3.500c0 5 8 5.500 8 8.500s-8 3.500-8 8.500M16 3.500c0 5-8 5.500-8 8.500s8 3.500 8 8.500",
);
pub const LOCK: Icon = line(
    "M7.500 10.500h9a1.500 1.500 0 0 1 1.500 1.500v6.500a1.500 1.500 0 0 1-1.500 1.500h-9A1.500 1.500 0 0 1 6 18.500V12a1.500 1.500 0 0 1 1.500-1.500zM8.500 10.500V8a3.500 3.500 0 0 1 7 0v2.500",
);
pub const SCREEN: Icon = line(
    "M8.500 3h7a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zM3.500 4l17 16",
);
pub const RESTART: Icon = line("M19.500 12a7.500 7.500 0 1 1-2.600-5.700M17.500 2.800v4h-4");
pub const POWER: Icon = line("M12 3.500V12M7 6.200a7.600 7.600 0 1 0 10 0");
pub const DELETE: Icon = line(
    "M9.200 6H19a1.500 1.500 0 0 1 1.500 1.500v9A1.500 1.500 0 0 1 19 18H9.200l-6-6zM12 9.700l4.600 4.600M16.600 9.700 12 14.300",
);
