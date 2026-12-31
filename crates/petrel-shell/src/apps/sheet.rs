// SPDX-License-Identifier: GPL-3.0-or-later
//! A long text that can be written in. Only the paragraph that changes is broken into lines again, and
//! only the lines that are seen are drawn, so it stays quick however long it is.

use std::borrow::Cow;
use std::collections::HashMap;

use petrel_render::{Align, Look, Painter, Rect};

use crate::ui::{Id, Key, Kind, Ui, id, nth};
use crate::{HEIGHT, REGULAR, WIDTH};

const SIZE: f32 = 16.0;
const LINE: f32 = 24.0;
const LEFT: f32 = 24.0;
const WIDE: f32 = WIDTH - LEFT * 2.0;
/// Letters are set a little looser than they are measured.
const LOOSE: f32 = 0.0028 * SIZE;

#[derive(Default)]
struct Paragraph {
    text: String,
    /// Where each line begins and ends, in bytes.
    lines: Vec<(usize, usize)>,
}

#[derive(Default)]
pub(super) struct Sheet {
    paragraphs: Vec<Paragraph>,
    /// The paragraph, and the place in it in bytes.
    cursor: (usize, usize),
    /// How much is written, in bytes.
    long: usize,
    /// How wide each letter is.
    widths: HashMap<char, f32>,
}

/// Breaks a paragraph after spaces, or anywhere in a word that is longer than a line.
fn lines(text: &str, mut wide: impl FnMut(char) -> f32) -> Vec<(usize, usize)> {
    let mut lines = Vec::new();
    let (mut from, mut used) = (0, 0.0);
    // The last place to break at, and how much of the line was used there.
    let mut space: Option<(usize, f32)> = None;
    for (i, c) in text.char_indices() {
        let w = wide(c);
        while used + w > WIDE && c != ' ' && i > from {
            let (at, before) = space.take().unwrap_or((i, used));
            lines.push((from, at));
            from = at;
            used -= before;
        }
        used += w;
        if c == ' ' {
            space = Some((i + 1, used));
        }
    }
    lines.push((from, text.len()));
    lines
}

/// A line without signs that have no shape.
fn shown(text: &str) -> Cow<'_, str> {
    if !text.contains(char::is_control) {
        return text.into();
    }
    let text = text.replace('\t', "    ");
    text.replace(char::is_control, "").into()
}

fn spread(p: &mut Painter, text: &str) -> f32 {
    let text = shown(text);
    p.width(&text, SIZE, REGULAR) + text.chars().count() as f32 * LOOSE
}

impl Sheet {
    pub fn new(text: &str) -> Self {
        let paragraphs = text.split('\n').map(|text| Paragraph {
            text: text.to_owned(),
            lines: Vec::new(),
        });
        Self {
            paragraphs: paragraphs.collect(),
            cursor: (0, 0),
            long: text.len(),
            widths: HashMap::new(),
        }
    }

    pub fn text(&self) -> String {
        let texts: Vec<&str> = self.paragraphs.iter().map(|p| p.text.as_str()).collect();
        texts.join("\n")
    }

    /// In bytes.
    pub fn long(&self) -> usize {
        self.long
    }

    /// True if the text changed.
    pub fn press(&mut self, key: Key) -> bool {
        let (at, byte) = self.cursor;
        let paragraph = &mut self.paragraphs[at];
        let before = paragraph.text[..byte].chars().next_back();
        match key {
            Key::Enter | Key::Char('\n') => {
                let rest = paragraph.text.split_off(byte);
                paragraph.lines.clear();
                let next = Paragraph {
                    text: rest,
                    lines: Vec::new(),
                };
                self.paragraphs.insert(at + 1, next);
                self.cursor = (at + 1, 0);
                self.long += 1;
            }
            Key::Char(c) => {
                paragraph.text.insert(byte, c);
                paragraph.lines.clear();
                self.cursor.1 += c.len_utf8();
                self.long += c.len_utf8();
            }
            Key::Delete => match before {
                Some(c) => {
                    self.cursor.1 -= c.len_utf8();
                    paragraph.text.remove(self.cursor.1);
                    paragraph.lines.clear();
                    self.long -= c.len_utf8();
                }
                None if at > 0 => {
                    let gone = self.paragraphs.remove(at);
                    let last = &mut self.paragraphs[at - 1];
                    self.cursor = (at - 1, last.text.len());
                    last.text.push_str(&gone.text);
                    last.lines.clear();
                    self.long -= 1;
                }
                None => return false,
            },
            Key::Left => {
                match before {
                    Some(c) => self.cursor.1 -= c.len_utf8(),
                    None if at > 0 => self.cursor = (at - 1, self.paragraphs[at - 1].text.len()),
                    None => {}
                }
                return false;
            }
            Key::Right => {
                match paragraph.text[byte..].chars().next() {
                    Some(c) => self.cursor.1 += c.len_utf8(),
                    None if at + 1 < self.paragraphs.len() => self.cursor = (at + 1, 0),
                    None => {}
                }
                return false;
            }
        }
        true
    }

    /// Breaks into lines what has none yet. Returns how many there are.
    fn arrange(&mut self, p: &mut Painter) -> usize {
        let widths = &mut self.widths;
        let mut count = 0;
        for paragraph in &mut self.paragraphs {
            if paragraph.lines.is_empty() {
                paragraph.lines = lines(&paragraph.text, |c| {
                    *widths.entry(c).or_insert_with(|| {
                        let mut buffer = [0; 4];
                        spread(p, c.encode_utf8(&mut buffer))
                    })
                });
            }
            count += paragraph.lines.len();
        }
        count
    }

    /// Draws the lines that can be seen on a page, below `top`. With `field` it can be written in.
    /// `moved` tells that the cursor shall be brought into view. Returns how tall all of it is.
    pub fn show(&mut self, ui: &mut Ui, page: Id, top: f32, field: Option<Id>, moved: bool) -> f32 {
        let tall = self.arrange(ui.p) as f32 * LINE;
        let ink = ui.theme.ink;
        let offset = ui.scrolled(page);
        let seen = (offset - LINE, offset + HEIGHT);
        if let Some(field) = field {
            let area = Rect::new(0.0, top - 10.0, WIDTH, tall.max(500.0) + 70.0);
            ui.hot(field, area, Kind::Tap);
            if let Some((x, y)) = ui.tapped(field) {
                self.point(ui.p, x - LEFT, ((y - top) / LINE).max(0.0) as usize);
                ui.focus(field);
            }
        }
        let mut y = top;
        let mut caret = None;
        for (i, paragraph) in self.paragraphs.iter().enumerate() {
            let own = self.cursor.0 == i;
            let end = y + paragraph.lines.len() as f32 * LINE;
            if !own && (end < seen.0 || y > seen.1) {
                y = end;
                continue;
            }
            let on = paragraph.lines.iter().rposition(|l| l.0 <= self.cursor.1);
            for (n, &(from, to)) in paragraph.lines.iter().enumerate() {
                if own && on == Some(n) {
                    caret = Some((spread(ui.p, &paragraph.text[from..self.cursor.1]), y));
                }
                if y > seen.0 && y < seen.1 {
                    let text = shown(&paragraph.text[from..to]);
                    let base = y + 17.5;
                    ui.p.text(LEFT, base, &text, SIZE, REGULAR, ink, Align::Left);
                }
                y += LINE;
            }
        }
        if let (Some(field), Some((x, y))) = (field, caret)
            && ui.focused(field)
        {
            // It glides to where the next letter will be.
            let x = ui.to(id("sheet x"), LEFT + x, 0.09, 1.0);
            let glided = ui.to(nth(id("sheet x"), 1), y, 0.12, 1.0);
            let r = Rect::new(x - 0.6, glided + 1.5, 2.2, LINE - 3.0);
            ui.p.shape(r, Look::paint(ui.theme.accent, 1.1));
            if moved {
                ui.scroll_into_view(page, y, y + LINE);
            }
        }
        tall
    }

    /// Puts the cursor to the place in a line that is closest to `x`.
    fn point(&mut self, p: &mut Painter, x: f32, mut line: usize) {
        let last = self.paragraphs.len() - 1;
        for (i, paragraph) in self.paragraphs.iter().enumerate() {
            let count = paragraph.lines.len();
            if line >= count && i < last {
                line -= count;
                continue;
            }
            let (from, to) = paragraph.lines[line.min(count - 1)];
            let mut best = (f32::MAX, from);
            let text = &paragraph.text[from..to];
            for at in text.char_indices().map(|(i, _)| i).chain([text.len()]) {
                let away = (spread(p, &text[..at]) - x).abs();
                if away < best.0 {
                    best = (away, from + at);
                }
            }
            self.cursor = (i, best.1);
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writing_over_lines() {
        let mut sheet = Sheet::new("ab\n\ncd");
        for key in [Key::Right, Key::Right, Key::Right, Key::Right, Key::Right] {
            assert!(!sheet.press(key));
        }
        assert_eq!(sheet.cursor, (2, 1));
        assert!(sheet.press(Key::Enter));
        assert!(sheet.press(Key::Char('é')));
        assert_eq!(sheet.text(), "ab\n\nc\néd");
        for _ in 0..4 {
            assert!(sheet.press(Key::Delete));
        }
        assert_eq!((sheet.text().as_str(), sheet.cursor), ("ab\nd", (1, 0)));
        assert_eq!(sheet.long(), sheet.text().len());
        for _ in 0..3 {
            sheet.press(Key::Delete);
        }
        assert!(!sheet.press(Key::Delete));
        assert_eq!((sheet.text().as_str(), sheet.long()), ("d", 1));
        sheet.press(Key::Left);
        assert_eq!(sheet.cursor, (0, 0));
    }

    #[test]
    fn lines_lose_nothing() {
        let parts = |text: &str| {
            let lines = lines(text, |_| WIDE / 8.0);
            let texts = lines.iter().map(|&(a, b)| text[a..b].to_owned());
            texts.collect::<Vec<_>>()
        };
        assert_eq!(parts("one two three"), ["one two ", "three"]);
        assert_eq!(parts(""), [""]);
        assert_eq!(parts("ab ccccccccccéé d"), ["ab ", "cccccccc", "ccéé d"]);
        assert_eq!(parts("12345678 12345678"), ["12345678 ", "12345678"]);
        let text = "x yy zzz ".repeat(40);
        assert_eq!(parts(&text).concat(), text);
    }

    #[test]
    fn signs_without_a_shape_are_left_out() {
        assert_eq!(shown("a\tb\r\u{7}"), "a    b");
        assert!(matches!(shown("plain"), Cow::Borrowed(_)));
    }
}
