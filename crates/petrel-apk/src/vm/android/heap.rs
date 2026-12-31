// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

const LIMIT: usize = 64 << 20;

impl Vm {
    // At an event boundary no interpreter registers live on the Rust stack.
    // Words are untyped, so a small integer can conservatively retain an object.
    pub(super) fn collect(&mut self) -> Result<()> {
        if self.left > self.collect_at {
            return Ok(());
        }
        let u = &self.ui;
        let mut todo = vec![
            u.activity,
            u.application,
            u.root,
            u.focus,
            u.popup,
            u.canvas,
            u.event,
        ];
        todo.extend(self.cache.classes.values().copied());
        self.work.roots(&mut todo);
        todo.extend(u.hits.iter().map(|h| h.0));
        todo.extend(u.pressed.map(|h| h.0));
        todo.extend(u.fling.map(|f| f.0));
        todo.extend(u.drag.map(|h| h.0));
        todo.extend(u.queue.values().map(|v| v.0));
        for &(activity, root, _) in &u.stack {
            todo.extend([activity, root]);
        }
        todo.extend(self.statics.values().chain(self.intern.values()).copied());
        let mut marked = vec![false; self.heap.len()];
        while let Some(id) = todo.pop() {
            let Some(flag) = marked.get_mut(id as usize) else {
                continue;
            };
            if *flag || id == 0 {
                continue;
            }
            *flag = true;
            let o = &self.heap[id as usize];
            todo.extend(o.slots.values().copied());
            todo.extend(o.fields.values().copied());
            if !matches!(
                o.class.as_str(),
                "[B" | "[I" | "[S" | "[F" | "[D" | "[C" | "[Z" | "[J"
            ) {
                todo.extend(o.data.iter().copied());
            }
        }
        self.free.clear();
        let mut used = self.live_globals();
        for (i, o) in self.heap.iter_mut().enumerate().skip(1) {
            if !marked[i] {
                *o = Obj::default();
                self.free.push(i);
                continue;
            }
            used += o.slots.len() * 64
                + 320
                + o.class.capacity()
                + o.text.capacity()
                + 8 * o.data.capacity();
            used += o.fields.keys().map(|k| 128 + k.len()).sum::<usize>();
            used += o.picture.as_ref().map_or(0, |p| p.rgba.len());
        }
        self.left = LIMIT.checked_sub(used).ok_or("heap limit")?;
        self.collect_at = self.left.saturating_sub(4 << 20).max(self.left / 2);
        Ok(())
    }

    fn live_globals(&self) -> usize {
        let store = &self.ui.store;
        let tables = self
            .statics
            .keys()
            .chain(self.intern.keys())
            .chain(self.initialized.keys());
        let files = store
            .files
            .iter()
            .map(|(k, v)| 128 + k.len() + v.capacity());
        let prefs = store.prefs.iter().map(|((g, k), v)| {
            160 + g.len()
                + k.len()
                + match v {
                    Stored::Text(s) => s.capacity(),
                    Stored::Num(_) => 8,
                }
        });
        self.cache.literals.len() * 64
            + self
                .cache
                .classes
                .keys()
                .map(|k| 128 + k.len())
                .sum::<usize>()
            + tables
                .map(|k| 128 + k.len())
                .chain(files)
                .chain(prefs)
                .sum::<usize>()
    }
}
