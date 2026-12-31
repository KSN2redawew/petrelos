// SPDX-License-Identifier: GPL-3.0-or-later
//! What an .apk file is, and the way to run it. A part of the page with a file's details.

use std::path::Path;

use petrel_render::{Align, Look, Rect};

use super::{APPS, Face, tile};
use crate::android::AndroidInfo;
use crate::ui::{Style, Ui, id};
use crate::wifi::{fit, readable};
use crate::{HEAVY, MARGIN, MEDIUM, WIDTH, faded, icons};

/// Shows it from `ui.y` on, and leaves `ui.y` below it.
pub(super) fn show(ui: &mut Ui, path: &Path) {
    let looked = ui.system.android.looked.as_ref();
    let info = match looked {
        Some((of, info)) if of == path => info.clone(),
        _ => {
            ui.card_of(CARD);
            ui.y += CARD + 14.0;
            return;
        }
    };
    match info {
        Ok(info) => app(ui, path, &info),
        Err(why) => {
            ui.note(&format!("It cannot run here: {}.", readable(&why, 300)));
            ui.space(12.0);
        }
    }
}

const CARD: f32 = 178.0;
const RUN: Style = Style::Accent;

fn app(ui: &mut Ui, path: &Path, info: &AndroidInfo) {
    let (ink, top) = (ui.theme.ink, ui.y);
    let r = Rect::new(MARGIN, top, WIDTH - MARGIN * 2.0, CARD);
    ui.p.shape(r, Look::paint(ui.theme.card, 24.0));
    let face = Face {
        name: info.name.clone(),
        icon: icons::PACKAGE,
        color: 0x3B7350,
        stamp: info.icon.clone(),
    };
    let icon = Rect::new(r.x + 18.0, top + 18.0, 64.0, 64.0);
    tile(ui.p, &face, icon, 21.0, 1.0);
    let (x, wide) = (icon.x + 80.0, r.w - 116.0);
    let name = fit(ui.p, &info.name, 21.0, HEAVY, wide);
    ui.p.text(x, top + 45.0, &name, 21.0, HEAVY, ink, Align::Left);
    let soft = faded(ink, 0.62);
    let version = fit(
        ui.p,
        &format!("Version {}", info.version),
        14.0,
        MEDIUM,
        wide,
    );
    ui.p.text(x, top + 67.0, &version, 14.0, MEDIUM, soft, Align::Left);

    let there = ui.system.android.find(&info.package);
    let button = Rect::new(r.x + 18.0, top + 104.0, r.w - 36.0, 54.0);
    let full = there.is_none() && ui.system.android.all.iter().all(Option::is_some);
    if full {
        let y = button.center().1 + 5.0;
        let text = "The home screen is full. Remove an app first.";
        ui.p.text(button.x, y, text, 14.0, MEDIUM, soft, Align::Left);
    } else if ui.button(id("open package"), button, "Open", RUN) {
        let slot = ui.system.android.add(path.to_owned(), info.clone());
        ui.system.android.opens = slot.map(|slot| APPS.len() + slot);
    }
    ui.y = top + CARD + 6.0;
    if let Some(slot) = there {
        ui.space(6.0);
        let r = Rect::new(MARGIN, ui.y, WIDTH - MARGIN * 2.0, 50.0);
        if ui.button(
            id("remove package"),
            r,
            "Remove from home screen",
            Style::Quiet,
        ) {
            ui.system.android.remove(slot);
            ui.system.android.leaves = Some(APPS.len() + slot);
        }
        ui.y += 56.0;
    }
    if !info.wants.is_empty() {
        let wants = info.wants.iter().map(|want| readable(want, 60));
        let wants = wants.take(8).collect::<Vec<_>>().join(", ");
        ui.space(4.0);
        ui.note(&format!(
            "It asks for: {wants}. Apps can only vibrate so far. They get nothing else, and no \
             access to your files."
        ));
    }
    ui.space(12.0);
}
