// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
impl Vm {
    fn widget(&mut self, c: &str, text: &str) -> Result<i64> {
        let id = self.alloc(c)?;
        self.view_init(id, c)?;
        self.charge(text.len())?;
        self.edit(id)?.text = text.into();
        Ok(id)
    }
    pub(super) fn dismiss(&mut self) {
        self.ui.popup = 0;
        self.ui.dirty = true
    }
    pub(super) fn popup(&mut self, id: i64) -> Result<i64> {
        let root = self.card()?;
        let menu = self.obj(id)?.class == "Landroid/view/Menu;";
        if menu {
            let count = self.obj(id)?.data.len();
            if count > 128 {
                return Err("menu limit".into());
            }
            for i in 0..count {
                let item = get(&self.obj(id)?.data, i)?;
                if self.field(item, "hidden")? != 0 {
                    continue;
                }
                let row = self.widget("Landroid/widget/TextView;", &self.text_of(item)?)?;
                if self.obj(item)?.fields.contains_key("checked") {
                    self.set(row, "toggle", 1)?;
                    self.set(row, "checked", self.field(item, "checked")?)?;
                }
                self.set(row, "menuItem", item)?;
                self.set(row, "owner", self.field(id, "owner")?)?;
                self.add(root, row)?;
            }
        } else {
            for key in [
                "Title",
                "Message",
                "PositiveButton",
                "NegativeButton",
                "NeutralButton",
            ] {
                let text = self.field(id, key)?;
                if text == 0 {
                    continue;
                }
                let button = key.ends_with("Button");
                let row = self.widget(
                    if button {
                        "Landroid/widget/Button;"
                    } else {
                        "Landroid/widget/TextView;"
                    },
                    &self.text_of(text)?,
                )?;
                if !button {
                    let title = key == "Title";
                    let density = self.ui.screen.density;
                    for (side, room) in
                        [("Left", 20.), ("Right", 20.), ("Top", 12.), ("Bottom", 8.)]
                    {
                        self.set(row, &format!("padding{side}"), (room * density) as i64)?;
                    }
                    self.set(row, "textStyle", title as i64)?;
                    let size = if title { 20. } else { 16. };
                    self.set(row, "textSize", (size * density) as i64)?;
                }
                if key == "Message" {
                    self.set(id, "messageView", row)?;
                }
                if button {
                    self.set(row, "dialog", id)?;
                    self.set(
                        row,
                        "which",
                        match key {
                            "PositiveButton" => -1,
                            "NegativeButton" => -2,
                            _ => -3,
                        },
                    )?;
                    self.set(
                        row,
                        "dialogListener",
                        self.field(id, &format!("{key}Listener"))?,
                    )?;
                }
                self.add(root, row)?;
            }
        }
        self.present(root)?;
        Ok(id)
    }

    /// An empty column for a menu, a list or a question.
    fn card(&mut self) -> Result<i64> {
        let root = self.widget("Landroid/widget/LinearLayout;", "")?;
        self.set(root, "orientation", 1)?;
        self.set(root, "layout_width", -1)?;
        self.set(root, "layout_height", -2)?;
        for side in ["Top", "Bottom"] {
            let room = (8. * self.ui.screen.density) as i64;
            self.set(root, &format!("padding{side}"), room)?;
        }
        Ok(root)
    }

    /// Shows a card over the app. What does not fit can be scrolled to.
    fn present(&mut self, card: i64) -> Result<()> {
        let scroll = self.widget("Landroid/widget/ScrollView;", "")?;
        self.add(scroll, card)?;
        self.ui.focus = 0;
        self.ui.popup = scroll;
        self.ui.dirty = true;
        Ok(())
    }

    /// The list of a spinner.
    pub(super) fn choices(&mut self, id: i64) -> Result<()> {
        let items = self.field(id, "items")?;
        let count = self.obj(items)?.data.len();
        if count == 0 {
            return Ok(());
        }
        if count > 1024 {
            return Err("spinner limit".into());
        }
        let root = self.card()?;
        let chosen = self.field(id, "selected")?;
        for i in 0..count {
            let item = get(&self.obj(items)?.data, i)?;
            let row = self.widget("Landroid/widget/TextView;", &self.text_of(item)?)?;
            self.set(row, "choice", i as i64 + 1)?;
            self.set(row, "spinner", id)?;
            self.set(row, "textStyle", (chosen == i as i64) as i64)?;
            self.add(root, row)?;
        }
        self.present(root)
    }
    pub(super) fn popup_click(&mut self, id: i64) -> Result<()> {
        let dialog = self.field(id, "dialog")?;
        let item = self.field(id, "menuItem")?;
        if dialog != 0 {
            self.dismiss();
            let l = self.field(id, "dialogListener")?;
            if l != 0 {
                self.callback(
                    l,
                    "onClick",
                    "(Landroid/content/DialogInterface;I)V",
                    &[dialog, self.field(id, "which")?],
                )?;
            }
        } else if item != 0 {
            self.dismiss();
            let owner = self.field(id, "owner")?;
            let listener = if owner == 0 {
                0
            } else {
                self.field(owner, "chosen")?
            };
            if listener != 0 {
                self.callback(
                    listener,
                    "onMenuItemClick",
                    "(Landroid/view/MenuItem;)Z",
                    &[item],
                )?;
            }
            if owner != 0 {
                return Ok(());
            }
            self.callback(
                self.ui.activity,
                "onOptionsItemSelected",
                "(Landroid/view/MenuItem;)Z",
                &[item],
            )?;
        } else if self.field(id, "menu")? != 0 {
            self.popup(self.field(id, "menu")?)?;
        } else if self.field(id, "choice")? != 0 {
            let choice = self.field(id, "choice")? - 1;
            self.dismiss();
            self.select(self.field(id, "spinner")?, choice as usize)?;
        }
        Ok(())
    }
    pub(super) fn menu(&mut self, id: i64) -> Result<()> {
        let mut c = self.obj(id)?.class.as_str();
        for _ in 0..64 {
            if self
                .apk
                .program
                .code
                .contains_key(&format!("{c}.onCreateOptionsMenu(Landroid/view/Menu;)Z"))
            {
                let menu = self.alloc("Landroid/view/Menu;")?;
                if self.callback(id, "onCreateOptionsMenu", "(Landroid/view/Menu;)Z", &[menu])? != 0
                    && !self.obj(menu)?.data.is_empty()
                {
                    let button = self.widget("Landroid/widget/Button;", "Menu")?;
                    self.set(button, "menu", menu)?;
                    self.set(id, "menuButton", button)?;
                }
                break;
            }
            c = self.parent(c);
            if c.is_empty() {
                break;
            }
        }
        Ok(())
    }
    pub(super) fn dialog_method(
        &mut self,
        id: i64,
        c: &str,
        n: &str,
        s: &str,
        args: &[i64],
    ) -> Result<i64> {
        match n {
            "<init>" => Ok(0),
            "getContext" => Ok(self.ui.activity),
            "findViewById" if get(args, 1)? == 0x0102000b => self.field(id, "messageView"),
            "setTitle" | "setMessage" | "setPositiveButton" | "setNegativeButton"
            | "setNeutralButton" => {
                let key = n.strip_prefix("set").ok_or(BAD)?;
                let a = get(args, 1)?;
                let text = if s.starts_with("(I") {
                    self.string(&self.resource_text(a)?)?
                } else {
                    a
                };
                self.set(id, key, text)?;
                if key.ends_with("Button") {
                    self.set(id, &format!("{key}Listener"), get(args, 2)?)?
                }
                Ok(id)
            }
            "create" | "show" => {
                let dialog = if c.ends_with("$Builder;") {
                    let v = self.alloc("Landroid/app/AlertDialog;")?;
                    for key in [
                        "Title",
                        "Message",
                        "PositiveButton",
                        "NegativeButton",
                        "NeutralButton",
                        "PositiveButtonListener",
                        "NegativeButtonListener",
                        "NeutralButtonListener",
                    ] {
                        self.set(v, key, self.field(id, key)?)?;
                    }
                    v
                } else {
                    id
                };
                if n == "show" {
                    self.popup(dialog)?;
                }
                Ok(dialog)
            }
            "cancel" | "dismiss" => {
                self.dismiss();
                Ok(0)
            }
            _ => missing(c, n, s),
        }
    }
}
