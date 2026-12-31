// SPDX-License-Identifier: GPL-3.0-or-later
//! What the phone is doing right now, as it was measured. Nothing here is estimated.

use petrel_render::{Align, Color, Look, Rect, mix, rgb};

use crate::apps::App;
use crate::ui::{Id, Ui, id, nth};
use crate::{HEAVY, MARGIN, MEDIUM, REGULAR, WIDTH, faded, lerp, part};

const KEPT: usize = 60;

pub(crate) struct Monitor {
    seen: u64,
    /// The newest last.
    busy: Vec<f32>,
    graphics: Vec<f32>,
}

impl Monitor {
    pub fn new() -> Self {
        Self {
            seen: 0,
            busy: Vec::new(),
            graphics: Vec::new(),
        }
    }

    /// A line through the last minute. It moves along as one piece when a new value comes.
    fn graph(ui: &mut Ui, key: Id, area: Rect, values: &[f32], seen: u64, color: Color) {
        let step = area.w / (KEPT - 1) as f32;
        let at = ui.to(key, seen as f32, 0.9, 1.0);
        let late = (seen as f32 - at).clamp(0.0, 1.0);
        for i in 0..3 {
            let y = area.y + area.h * i as f32 / 2.0;
            let line = Rect::new(area.x, y, area.w, 0.7);
            ui.p.shape(line, Look::paint(faded(ui.theme.ink, 0.10), 0.0));
        }
        ui.clipped(area.grow(3.0), |ui| {
            let count = values.len();
            let place = |i: usize| {
                let x = area.x + area.w - (count - 1 - i) as f32 * step + late * step;
                (x, area.y + area.h * (1.0 - values[i].clamp(0.0, 1.0)))
            };
            for i in 1..count {
                let (a, b) = (place(i - 1), place(i));
                let under = Rect::new(
                    a.0,
                    (a.1 + b.1) / 2.0,
                    step,
                    area.y + area.h - (a.1 + b.1) / 2.0,
                );
                ui.p.shape(under, Look::paint(faded(color, 0.16), 0.0));
                ui.p.line(a, b, 2.6, color);
            }
        });
    }
}

fn value(ui: &mut Ui, r: Rect, title: &str, text: &str, color: Color) {
    let soft = ui.theme.soft;
    ui.p.text(
        r.x + 18.0,
        r.y + 31.0,
        title,
        16.0,
        MEDIUM,
        soft,
        Align::Left,
    );
    let right = r.x + r.w - 18.0;
    ui.p.text(right, r.y + 34.0, text, 25.0, HEAVY, color, Align::Right);
}

impl App for Monitor {
    fn show(&mut self, ui: &mut Ui) {
        ui.system.wants_health = true;
        let health = ui.system.health.clone();
        if ui.system.measured != self.seen {
            self.seen = ui.system.measured;
            let count = health.cores.len().max(1) as f32;
            self.busy.push(health.cores.iter().sum::<f32>() / count);
            self.graphics.push(health.graphics.unwrap_or(0.0));
            for values in [&mut self.busy, &mut self.graphics] {
                let extra = values.len().saturating_sub(KEPT + 1);
                values.drain(..extra);
            }
        }
        ui.page(id("monitor"), "Monitor", false, |ui| {
            let t = ui.theme;
            ui.y = 148.0;
            if health.cores.is_empty() {
                ui.p.text(28.0, 180.0, "Measuring", 18.0, MEDIUM, t.soft, Align::Left);
                return 200.0;
            }
            ui.card_of(286.0);
            let r = ui.next_row(286.0);
            let busy = self.busy.last().copied().unwrap_or(0.0);
            let shown = ui.to(id("busy"), busy, 0.6, 1.0);
            value(ui, r, "Processor", &format!("{:.0}%", shown * 100.0), t.ink);
            let area = Rect::new(r.x + 18.0, r.y + 56.0, r.w - 36.0, 92.0);
            Self::graph(ui, id("busy graph"), area, &self.busy, self.seen, t.accent);
            // One bar for each core. They all move at once.
            let count = health.cores.len();
            let step = (r.w - 36.0 + 8.0) / count as f32;
            for (i, &core) in health.cores.iter().enumerate() {
                let bar = Rect::new(r.x + 18.0 + i as f32 * step, r.y + 172.0, step - 8.0, 70.0);
                let level = ui.to(nth(id("core"), i), core, 0.5, 0.75).clamp(0.0, 1.0);
                ui.p.shape(bar, Look::paint(faded(t.ink, 0.08), 9.0));
                let tall = lerp(9.0, bar.h, level);
                let lit = Rect::new(bar.x, bar.y + bar.h - tall, bar.w, tall);
                let warm = mix(t.accent, rgb(0xE0A030, 1.0), part(level, 0.60, 0.66));
                let color = mix(warm, t.alert, part(level, 0.82, 0.92));
                ui.p.shape(lit, Look::paint(color, 9.0));
                let name = (i + 1).to_string();
                let x = bar.center().0;
                ui.p.text(x, bar.y + 88.0, &name, 12.5, MEDIUM, t.soft, Align::Center);
            }
            if let Some((used, all)) = health.memory {
                ui.space(12.0);
                ui.card_of(84.0);
                let r = ui.next_row(84.0);
                value(ui, r, "Memory", &format!("{used:.1} of {all:.1} GB"), t.ink);
                let bar = Rect::new(r.x + 18.0, r.y + 54.0, r.w - 36.0, 12.0);
                ui.p.shape(bar, Look::paint(faded(t.ink, 0.08), 6.0));
                let level = ui.to(id("memory"), (used / all).clamp(0.0, 1.0), 0.6, 1.0);
                let lit = Rect::new(bar.x, bar.y, (bar.w * level).max(12.0), 12.0);
                ui.p.shape(lit, Look::paint(t.accent, 6.0));
            }
            if let Some(graphics) = health.graphics {
                ui.space(12.0);
                ui.card_of(164.0);
                let r = ui.next_row(164.0);
                let shown = ui.to(id("graphics"), graphics, 0.6, 1.0);
                value(ui, r, "Graphics", &format!("{:.0}%", shown * 100.0), t.ink);
                if let Some(speed) = health.graphics_speed {
                    let text = format!("{speed:.0} MHz");
                    ui.p.text(
                        r.x + 18.0,
                        r.y + 50.0,
                        &text,
                        13.5,
                        REGULAR,
                        t.soft,
                        Align::Left,
                    );
                }
                let area = Rect::new(r.x + 18.0, r.y + 66.0, r.w - 36.0, 80.0);
                Self::graph(
                    ui,
                    id("graphics graph"),
                    area,
                    &self.graphics,
                    self.seen,
                    t.accent,
                );
            }
            let heats = [
                ("Processor", health.processor_heat),
                ("Graphics", health.graphics_heat),
            ];
            let known: Vec<_> = heats
                .into_iter()
                .filter_map(|(name, heat)| Some((name, heat?)))
                .collect();
            if !known.is_empty() {
                ui.space(12.0);
                let gap = 10.0;
                let whole = WIDTH - MARGIN * 2.0 + 8.0;
                let wide = (whole - gap * (known.len() - 1) as f32) / known.len() as f32;
                for (i, (name, heat)) in known.iter().enumerate() {
                    let x = MARGIN - 4.0 + i as f32 * (wide + gap);
                    let r = Rect::new(x, ui.y, wide, 92.0);
                    ui.p.shape(r, Look::paint(t.card, 24.0));
                    let shown = ui.to(nth(id("heat"), i), *heat, 0.8, 1.0);
                    let text = format!("{shown:.0} °C");
                    let color = mix(t.ink, t.alert, ((heat - 55.0) / 25.0).clamp(0.0, 1.0));
                    ui.p.text(x + 18.0, r.y + 45.0, &text, 29.0, HEAVY, color, Align::Left);
                    ui.p.text(
                        x + 18.0,
                        r.y + 71.0,
                        name,
                        14.5,
                        MEDIUM,
                        t.soft,
                        Align::Left,
                    );
                }
                ui.y += 92.0;
            }
            ui.y + 20.0
        });
    }
}
