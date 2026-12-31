// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

// A counted search through one row of a two-dimensional array. The decoder
// checks all register dependencies before skipping any loop iterations.
pub(super) struct Search {
    index: usize,
    bound: usize,
    matrix: usize,
    row: usize,
    item: usize,
    needle: usize,
    outer: usize,
    object: usize,
    size_slot: usize,
    array_slot: usize,
}

impl Search {
    pub fn decode(w: &[usize], slots: &[Option<usize>]) -> Option<Self> {
        let head = w.get(..12)?;
        if head[0] & 255 != 82
            || head[2] & 255 != 53
            || head[4] & 255 != 84
            || head[6] & 255 != 70
            || head[8] & 255 != 68
            || head[10] & 255 != 51
        {
            return None;
        }
        let offset = 10 + head[11];
        let tail = w.get(offset..offset + 3)?;
        let index = tail[0] >> 8;
        if tail[0] & 255 != 216
            || tail[1] != 256 + index
            || tail[2] & 255 != 40
            || (tail[2] as i16 >> 8) as isize != -(offset as isize + 2)
        {
            return None;
        }
        let bound = (head[0] >> 8) & 15;
        let matrix = (head[4] >> 8) & 15;
        let row = head[6] >> 8;
        let item = head[8] >> 8;
        let needle = head[10] >> 12;
        let object = head[0] >> 12;
        let outer = head[7] >> 8;
        if head[2] >> 8 != index + 16 * bound
            || head[7] & 255 != matrix
            || object != head[4] >> 12
            || head[9] != row + 256 * index
            || head[10] >> 8 != item + 16 * needle
        {
            return None;
        }
        let mut mask = 0u32;
        for i in [index, bound, matrix, row, item] {
            if i >= 16 || mask & (1 << i) != 0 {
                return None;
            }
            mask |= 1 << i;
        }
        for i in [object, outer, needle] {
            if i < 16 && mask & (1 << i) != 0 {
                return None;
            }
        }
        Some(Self {
            index,
            bound,
            matrix,
            row,
            item,
            needle,
            object,
            outer,
            size_slot: slots.get(head[1]).copied().flatten()?,
            array_slot: slots.get(head[5]).copied().flatten()?,
        })
    }

    pub fn run(&self, heap: &[Obj], r: &mut [i64], budget: usize) -> Option<usize> {
        let id = *r.get(self.object)?;
        if id == 0 {
            return None;
        }
        let fields = &heap.get(id as usize)?.slots;
        let length = *fields.get(&self.size_slot)?;
        let matrix = *fields.get(&self.array_slot)?;
        let row = *heap
            .get(matrix as usize)?
            .data
            .get(*r.get(self.outer)? as usize)?;
        let data = &heap.get(row as usize)?.data;
        let i = usize::try_from(*r.get(self.index)?).ok()?;
        let limit = usize::try_from(i32::try_from(length).ok()?).ok()?;
        let key = *r.get(self.needle)? as i32;
        let rest = data.get(i..limit.min(data.len()))?;
        let count = rest
            .iter()
            .take(budget / 8)
            .take_while(|v| **v as i32 != key)
            .count();
        if count == 0 || self.bound.max(self.matrix).max(self.row).max(self.item) >= r.len() {
            return None;
        }
        r[self.index] = (i + count) as i64;
        r[self.item] = rest[count - 1];
        r[self.matrix] = matrix;
        r[self.row] = row;
        r[self.bound] = length;
        Some(8 * count)
    }
}
impl Vm {
    // Stay in a small dispatch loop for integer and array instructions.
    // Leave the PC at the first instruction that needs exception handling.
    pub(super) fn fast_ops(&mut self, code: &Code, r: &mut [i64], pc: &mut usize) -> Option<usize> {
        let slots = &self.apk.program.files.get(code.file)?.slots;
        let w = &code.words;
        let mut left = self.steps;
        if self.work.active() {
            left = left.min(self.work.until.saturating_sub(self.instructions) as usize)
        }
        let start = left;
        while left > 0 {
            let Some(&head) = w.get(*pc) else { break };
            let op = head & 255;
            let a = head >> 8;
            let (x, y) = (a & 15, a >> 4);
            let Some(&b) = w.get(*pc + 1) else { break };
            let (lo, hi) = (b & 255, b >> 8);
            match op {
                18 if x < r.len() => {
                    r[x] = (head as i16 >> 12) as i64;
                    *pc += 1;
                }
                40 => *pc = pc.wrapping_add_signed((head as i16 >> 8) as isize),
                50..=61 if x < r.len() && y < r.len() && (op < 56 || a < r.len()) => {
                    let (u, v) = if op < 56 {
                        (r[x] as i32, r[y] as i32)
                    } else {
                        (r[a] as i32, 0)
                    };
                    let taken = match op {
                        50 | 56 => u == v,
                        51 | 57 => u != v,
                        52 | 58 => u < v,
                        53 | 59 => u >= v,
                        54 | 60 => u > v,
                        _ => u <= v,
                    };
                    *pc = pc.wrapping_add_signed(if taken { b as i16 as isize } else { 2 });
                }
                68..=81 if a < r.len() && lo < r.len() && hi < r.len() && r[lo] != 0 => {
                    let Some(slot) = self
                        .heap
                        .get_mut(r[lo] as usize)
                        .and_then(|o| o.data.get_mut(r[hi] as usize))
                    else {
                        break;
                    };
                    if op < 75 {
                        r[a] = *slot
                    } else {
                        *slot = r[a]
                    }
                    *pc += 2;
                }
                82..=88 if x < r.len() && y < r.len() && r[y] != 0 => {
                    let Some(Some(slot)) = slots.get(b) else {
                        break;
                    };
                    if op == 82
                        && let Some(search) = Search::decode(&w[*pc..], slots)
                        && let Some(n) = search.run(&self.heap, r, left)
                    {
                        left -= n;
                        continue;
                    }
                    let Some(o) = self.heap.get(r[y] as usize) else {
                        break;
                    };
                    r[x] = o.slots.get(slot).copied().unwrap_or(0);
                    *pc += 2;
                }
                216 if a < r.len() && lo < r.len() => {
                    r[a] = (r[lo] as i32).wrapping_add(hi as i8 as i32) as i64;
                    *pc += 2;
                }
                _ => break,
            }
            left -= 1;
        }
        (start > left).then_some(start - left)
    }
}

#[test]
fn search_respects_limits_and_aliases() {
    let mut w = [
        0x9452, 0, 0x4235, 13, 0x9554, 1, 0x646, 0xa05, 0x744, 0x206, 0x3733, 2, 0x2d8, 0x102,
        0xf228,
    ];
    let slots = [Some(0), Some(1)];
    let search = Search::decode(&w, &slots).unwrap();
    let mut heap: Vec<Obj> = (0..4).map(|_| Obj::default()).collect();
    heap[1].slots.extend([(0, 4), (1, 2)]);
    heap[2].data.push(3);
    heap[3].data.extend([0, 5, 9, 10]);
    let mut r = [0; 11];
    r[9] = 1;
    r[3] = 9;
    assert_eq!(search.run(&heap, &mut r, 8), Some(8));
    assert_eq!(r[2], 1);
    assert_eq!(search.run(&heap, &mut r, 100), Some(8));
    assert_eq!((r[2], r[7]), (2, 5));
    assert_eq!(search.run(&heap, &mut r, 100), None);
    w[10] = 0x2733;
    assert!(Search::decode(&w, &slots).is_none());
}
