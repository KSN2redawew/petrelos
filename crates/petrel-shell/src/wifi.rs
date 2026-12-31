// SPDX-License-Identifier: GPL-3.0-or-later
//! What Wi-Fi looks like wherever it is shown, and how a stranger's text is written safely.

use petrel_render::{Color, Face, Look, Painter, Rect};

use crate::system::{Link, Wifi};
use crate::{faded, lerp};

/// Signs that draw nothing, or that turn the writing around them.
fn unseen(c: char) -> bool {
    matches!(c,
        '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{180B}'..='\u{180F}'
        | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{3164}'
        | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF0}'..='\u{FFFB}'
        | '\u{E0000}'..='\u{E0FFF}')
}

/// Text from outside, on one line and without signs that do something to the rest.
pub(crate) fn plain(text: &str) -> String {
    readable(text, 120)
}

/// The same with this many letters at most.
pub(crate) fn readable(text: &str, most: usize) -> String {
    let shown = text.chars().filter(|&c| !unseen(c));
    let shown: String = shown
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(most)
        .collect();
    shown.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The name of a network as it is shown. Anybody can call theirs anything.
pub(crate) fn name(name: &str) -> String {
    let shown = plain(name);
    match (name.is_empty(), shown.is_empty()) {
        (true, _) => "Hidden network".to_owned(),
        (_, true) => "Network without a readable name".to_owned(),
        _ => shown,
    }
}

/// As much of a line as fits.
pub(crate) fn fit(p: &mut Painter, text: &str, size: f32, face: Face, wide: f32) -> String {
    // Small letters are set a little looser than they are measured.
    let long = |p: &mut Painter, text: &str| {
        p.width(text, size, face) + text.chars().count() as f32 * 0.008 * size
    };
    if long(p, text) <= wide {
        return text.to_owned();
    }
    // No letter is so narrow that more than these could fit.
    let mut text: String = text
        .chars()
        .take((wide / size * 8.0) as usize + 1)
        .collect();
    while text.pop().is_some() {
        let shorter = format!("{}…", text.trim_end());
        if long(p, &shorter) <= wide {
            return shorter;
        }
    }
    String::new()
}

/// What goes on, in a few words.
pub(crate) fn state(wifi: &Wifi) -> String {
    match &wifi.link {
        _ if !wifi.on => "Off".to_owned(),
        Link::None => "Not connected".to_owned(),
        Link::Joining(_) => "Connecting…".to_owned(),
        Link::Joined { name: joined, .. } => name(joined),
        Link::Problem { .. } => "Could not connect".to_owned(),
    }
}

/// Four bars that end at `right` and stand on `bottom`. Returns where they begin.
pub(crate) fn bars(
    p: &mut Painter,
    (right, bottom): (f32, f32),
    tall: f32,
    count: f32,
    color: Color,
) -> f32 {
    let (wide, step) = (tall * 0.24, tall * 0.39);
    let left = right - step * 3.0 - wide;
    for i in 0..4 {
        let i = i as f32;
        let h = tall * (0.34 + 0.22 * i);
        let on = (count - i).clamp(0.0, 1.0);
        let r = Rect::new(left + i * step, bottom - h, wide, h);
        let color = faded(color, lerp(0.25, 1.0, on));
        p.shape(r, Look::paint(color, wide * 0.42));
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_harmless() {
        assert_eq!(name("Example"), "Example");
        assert_eq!(name(""), "Hidden network");
        assert_eq!(
            name("\u{202E}\u{200F}\n"),
            "Network without a readable name"
        );
        assert_eq!(name("a\u{202E}b\0\n\tc\u{200B}"), "ab c");
        assert_eq!(name("Ünï 網絡"), "Ünï 網絡");
        assert!(plain(&"W ".repeat(500)).chars().count() <= 120);
    }
}
