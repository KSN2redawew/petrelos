// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

pub(super) const DRAWER: &str = "Landroid/support/v4/widget/DrawerLayout;";

impl Vm {
    pub(super) fn drawer(&mut self, id: i64, n: &str, arg: i64) -> Result<i64> {
        match n {
            "setDrawerListener" => self.set(id, "listener", arg)?,
            "setFocusableInTouchMode" => self.set(id, "focusable", arg)?,
            "openDrawer" | "closeDrawer" => {
                let open = n == "openDrawer";
                let child = *self.obj(id)?.data.at(1)?;
                self.set(id, "open", open as i64)?;
                self.ui.dirty = true;
                let listener = self.field(id, "listener")?;
                if listener != 0 {
                    self.callback(
                        listener,
                        if open {
                            "onDrawerOpened"
                        } else {
                            "onDrawerClosed"
                        },
                        "(Landroid/view/View;)V",
                        &[child],
                    )?;
                }
            }
            _ => return missing(DRAWER, n, ""),
        }
        Ok(0)
    }
    pub(super) fn holder(&mut self, id: i64, n: &str, arg: i64) -> Result<i64> {
        match n {
            "getHolder" => {
                let existing = self.field(id, "holder")?;
                if existing != 0 {
                    return Ok(existing);
                }
                let h = self.alloc("Landroid/view/SurfaceHolder;")?;
                self.set(id, "holder", h)?;
                self.set(h, "view", id)?;
                return Ok(h);
            }
            "addCallback" => self.set(id, "callback", arg)?,
            "setFormat" => self.set(id, "format", arg)?,
            "lockCanvas" => {
                if self.ui.locked != 0 {
                    return Err("SurfaceHolder.lockCanvas already locked".into());
                }
                self.ui.locked = id;
                self.ui.pending.clear();
                self.ui.pending_bytes = 0;
                self.ui.origin = self.ui.surface_area;
                return Ok(self.ui.canvas);
            }
            "unlockCanvasAndPost" if self.ui.locked == id && arg == self.ui.canvas => {
                self.ui.locked = 0;
                self.ui.posted = std::mem::take(&mut self.ui.pending);
                self.ui.dirty = true;
            }
            _ => return missing("android/view/SurfaceHolder", n, ""),
        }
        Ok(0)
    }
    pub(super) fn surface(&mut self, id: i64, area: Area) -> Result<()> {
        let holder = self.field(id, "holder")?;
        if holder == 0 {
            return Ok(());
        }
        self.ui.surface_area = area;
        let cb = self.field(holder, "callback")?;
        if cb != 0 && self.field(holder, "created")? == 0 {
            self.set(holder, "created", 1)?;
            self.ui.posted.clear();
            self.callback(
                cb,
                "surfaceCreated",
                "(Landroid/view/SurfaceHolder;)V",
                &[holder],
            )?;
            let args = [
                holder,
                self.field(holder, "format")?,
                self.field(id, "width")?,
                self.field(id, "height")?,
            ];
            self.callback(
                cb,
                "surfaceChanged",
                "(Landroid/view/SurfaceHolder;III)V",
                &args,
            )?;
        }
        for i in 0..self.ui.posted.len() {
            self.draw(self.ui.posted.at(i)?.clone())?;
        }
        Ok(())
    }
}
