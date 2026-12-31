// SPDX-License-Identifier: GPL-3.0-or-later
//! Small coloured pictures, such as the icons and the figures of Android apps. They share one large
//! picture (the sheet), and each is copied there once, when it is first drawn.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// The sheet: how wide it is, and how tall.
pub(crate) const WIDE: u32 = 2048;
pub(crate) const HIGH: u32 = 1024;

/// A small picture.
#[derive(Debug)]
pub struct Stamp {
    id: u64,
    size: (u32, u32),
    /// Red, green, blue and opacity of each pixel, row by row. The colours are premultiplied.
    pixels: Vec<u8>,
}

impl Stamp {
    /// How wide and how tall one can be. A line is left free around it.
    pub const MOST: u32 = HIGH - 2;

    /// Takes pixels that are not premultiplied. `None` if they do not fit the size, or the size does not
    /// fit the sheet.
    pub fn new(size: (u32, u32), mut pixels: Vec<u8>) -> Option<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let fits = (1..=Self::MOST).contains(&size.0) && (1..=Self::MOST).contains(&size.1);
        if !fits || pixels.len() != size.0 as usize * size.1 as usize * 4 {
            return None;
        }
        for pixel in pixels.chunks_exact_mut(4) {
            let opacity = u16::from(pixel[3]);
            for color in &mut pixel[..3] {
                *color = ((u16::from(*color) * opacity + 127) / 255) as u8;
            }
        }
        Some(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            size,
            pixels,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }
}

#[derive(Default)]
pub(crate) struct Sheet {
    /// Empty until there is a first picture.
    pub pixels: Vec<u8>,
    /// Rows that changed since the sheet was last sent to the GPU.
    pub dirty: Option<(u32, u32)>,
    /// How often it began again. Then the same place shows something else.
    pub begun: u64,
    /// Where each picture is: left, top, right and bottom, as parts of the sheet.
    places: HashMap<u64, [f32; 4]>,
    /// How far each row is filled, where it begins, and how tall it is.
    rows: Vec<(u32, u32, u32)>,
    full: bool,
}

impl Sheet {
    /// Call before building a frame. Begins again if the last frame filled the sheet.
    pub fn begin(&mut self) {
        if self.full {
            self.places.clear();
            self.rows.clear();
            self.full = false;
            self.begun += 1;
        }
    }

    /// Where a picture is. `None` if there is no room for it in this frame.
    pub fn place(&mut self, stamp: &Stamp) -> Option<[f32; 4]> {
        if let Some(place) = self.places.get(&stamp.id) {
            return Some(*place);
        }
        let (w, h) = stamp.size;
        let (left, top) = self.room(w + 2, h + 2)?;
        if self.pixels.is_empty() {
            self.pixels = vec![0; (WIDE * HIGH * 4) as usize];
        }
        // The pixels at its edges once more around it, for what is read between two of them.
        for row in 0..h + 2 {
            let from = (row.clamp(1, h) - 1) as usize * w as usize * 4;
            let line = &stamp.pixels[from..from + w as usize * 4];
            let to = ((top + row) * WIDE + left) as usize * 4;
            let to = &mut self.pixels[to..to + (w as usize + 2) * 4];
            to[..4].copy_from_slice(&line[..4]);
            to[4..4 + line.len()].copy_from_slice(line);
            to[4 + line.len()..].copy_from_slice(&line[line.len() - 4..]);
        }
        let (a, b) = self.dirty.unwrap_or((top, top));
        self.dirty = Some((a.min(top), b.max(top + h + 2)));
        let part = |v: u32, of: u32| v as f32 / of as f32;
        let place = [
            part(left + 1, WIDE),
            part(top + 1, HIGH),
            part(left + 1 + w, WIDE),
            part(top + 1 + h, HIGH),
        ];
        self.places.insert(stamp.id, place);
        Some(place)
    }

    /// Finds room in a row of about the same height, or starts a new one.
    fn room(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let fits =
            |row: &&mut (u32, u32, u32)| row.0 + w <= WIDE && h <= row.2 && row.2 <= h + h / 3 + 8;
        if let Some(row) = self.rows.iter_mut().filter(fits).min_by_key(|row| row.2) {
            row.0 += w;
            return Some((row.0 - w, row.1));
        }
        let y = self.rows.last().map_or(0, |row| row.1 + row.2);
        if y + h > HIGH {
            // Beside something taller is better than nowhere.
            let fits = |row: &&mut (u32, u32, u32)| row.0 + w <= WIDE && h <= row.2;
            let row = self.rows.iter_mut().filter(fits).min_by_key(|row| row.2);
            let Some(row) = row else {
                self.full = true;
                return None;
            };
            row.0 += w;
            return Some((row.0 - w, row.1));
        }
        self.rows.push((w, y, h));
        Some((0, y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stamp_is_copied_once_with_its_edges() {
        let mut sheet = Sheet::default();
        let red_and_half_green = vec![255, 0, 0, 255, 0, 255, 0, 128];
        let stamp = Stamp::new((2, 1), red_and_half_green).unwrap();
        let place = sheet.place(&stamp).unwrap();
        assert_eq!(place[0] * WIDE as f32, 1.0);
        assert_eq!(place[2] * WIDE as f32, 3.0);
        assert_eq!(sheet.dirty.take(), Some((0, 3)));
        for row in 0..3 {
            let at = (row * WIDE * 4) as usize;
            let line = &sheet.pixels[at..at + 16];
            let wanted = [
                255, 0, 0, 255, 255, 0, 0, 255, 0, 128, 0, 128, 0, 128, 0, 128,
            ];
            assert_eq!(line, wanted, "row {row}");
        }
        assert_eq!(sheet.place(&stamp), Some(place));
        assert_eq!(sheet.dirty, None, "it is there already");
    }

    #[test]
    fn a_full_sheet_begins_again() {
        let mut sheet = Sheet::default();
        let stamp = || Stamp::new((1000, 500), vec![9; 2_000_000]).unwrap();
        for _ in 0..4 {
            assert!(sheet.place(&stamp()).is_some());
        }
        let last = stamp();
        assert!(sheet.place(&last).is_none());
        sheet.begin();
        assert!(sheet.place(&last).is_some());
        assert_eq!(sheet.begun, 1);
    }

    #[test]
    fn small_ones_find_room_beside_a_large_one() {
        let mut sheet = Sheet::default();
        let stamp = |w: u32, h: u32| Stamp::new((w, h), vec![9; (w * h * 4) as usize]).unwrap();
        sheet.place(&stamp(620, Stamp::MOST)).unwrap();
        for _ in 0..20 {
            assert!(sheet.place(&stamp(60, 60)).is_some());
        }
    }

    #[test]
    fn refuses_what_does_not_fit() {
        assert!(Stamp::new((1, 1), vec![0; 3]).is_none());
        assert!(Stamp::new((0, 1), vec![]).is_none());
        assert!(Stamp::new((Stamp::MOST + 1, 1), vec![0; 4 * (HIGH as usize - 1)]).is_none());
    }
}
