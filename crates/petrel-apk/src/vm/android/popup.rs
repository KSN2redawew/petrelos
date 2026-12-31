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
        let root = self.widget("Landroid/widget/LinearLayout;", "")?;
        self.set(root, "orientation", 1)?;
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
                let row = self.widget("Landroid/widget/Button;", &self.text_of(item)?)?;
                if self.obj(item)?.fields.contains_key("checked") {
                    self.set(row, "toggle", 1)?;
                    self.set(row, "checked", self.field(item, "checked")?)?;
                }
                self.set(row, "menuItem", item)?;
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
        self.ui.focus = 0;
        self.ui.popup = root;
        self.ui.dirty = true;
        Ok(id)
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
            self.callback(
                self.ui.activity,
                "onOptionsItemSelected",
                "(Landroid/view/MenuItem;)Z",
                &[item],
            )?;
        } else if self.field(id, "menu")? != 0 {
            self.popup(self.field(id, "menu")?)?;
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
