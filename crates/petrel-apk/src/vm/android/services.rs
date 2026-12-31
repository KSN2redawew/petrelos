// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

impl Vm {
    pub(super) fn toolbar(&mut self) -> Result<i64> {
        let id = self.ui.activity;
        let old = self.field(id, "toolbar")?;
        if old != 0 {
            return Ok(old);
        }
        let bar = self.alloc("Landroid/widget/Toolbar;")?;
        self.set(bar, "view", 1)?;
        self.set(id, "toolbar", bar)?;
        Ok(bar)
    }
    pub(super) fn audio(&mut self, c: &str, n: &str, s: &str, args: &[i64]) -> Result<i64> {
        let id = get(args, 0)?;
        match (c, n) {
            ("Landroid/media/AudioTrack$Builder;", "build") => {
                self.exception = self.alloc("Ljava/lang/UnsupportedOperationException;")?;
                Err("AudioTrack.build failed because no audio output is available".into())
            }
            ("Landroid/media/AudioTrack;", "<init>") => {
                self.ui.toast = Some("AudioTrack has no audio output".into());
                self.set(id, "sampleRate", get(args, 2)?).map(|_| 0)
            }
            ("Landroid/media/AudioTrack;", "getState") => Ok(0),
            ("Landroid/media/AudioTrack;", "getSampleRate") => self.field(id, "sampleRate"),
            ("Landroid/media/AudioTrack;", "release") => self.set(id, "released", 1).map(|_| 0),
            ("Landroid/media/AudioTrack;", "getMinBufferSize") => Ok(-1),
            (
                "Landroid/media/AudioFormat$Builder;" | "Landroid/media/AudioAttributes$Builder;",
                "build",
            ) => {
                let ty = c.replace("$Builder", "");
                let obj = self.alloc(&ty)?;
                for key in [
                    "setUsage",
                    "setContentType",
                    "setEncoding",
                    "setChannelMask",
                ] {
                    self.set(obj, key, self.field(id, key)?)?;
                }
                Ok(obj)
            }
            (
                "Landroid/media/AudioTrack$Builder;"
                | "Landroid/media/AudioFormat$Builder;"
                | "Landroid/media/AudioAttributes$Builder;",
                "<init>",
            ) => Ok(0),
            (
                _,
                "setUsage" | "setContentType" | "setEncoding" | "setChannelMask"
                | "setAudioAttributes" | "setAudioFormat",
            ) => {
                self.set(id, n, get(args, 1)?)?;
                Ok(id)
            }
            _ => missing(c, n, s),
        }
    }
    pub(super) fn recreate(&mut self) -> Result<i64> {
        let id = self.ui.activity;
        let ty = self.obj(id)?.class.clone();
        let intent = self.field(id, "intent")?;
        for method in ["onPause", "onStop", "onDestroy"] {
            self.callback(id, method, "()V", &[])?;
        }
        self.ui.activity = 0;
        self.launch(&ty, intent)?;
        Ok(0)
    }
}
impl Vm {
    pub(super) fn fragments(&mut self, c: &str, n: &str, s: &str, args: &[i64]) -> Result<i64> {
        let id = get(args, 0)?;
        let a = || get(args, 1);
        match n {
            "getFragmentManager" => {
                let mut manager = self.field(id, "fragments")?;
                if manager == 0 {
                    manager = self.alloc("Landroid/app/FragmentManager;")?;
                    self.set(id, "fragments", manager)?
                }
                Ok(manager)
            }
            "findFragmentByTag" => self.field(id, &format!("tag:{}", self.text_of(a()?)?)),
            "beginTransaction" => {
                let transaction = self.alloc("Landroid/app/FragmentTransaction;")?;
                self.set(transaction, "manager", id)?;
                Ok(transaction)
            }
            "add" if args.len() == 3 => {
                self.set(id, "fragment", a()?)?;
                self.set(id, "tag", get(args, 2)?)?;
                Ok(id)
            }
            "commit" => {
                let manager = self.field(id, "manager")?;
                let fragment = self.field(id, "fragment")?;
                let tag = self.text_of(self.field(id, "tag")?)?;
                self.set(manager, &format!("tag:{tag}"), fragment)?;
                self.set(manager, "pending", fragment)?;
                Ok(id)
            }
            "executePendingTransactions" => {
                let f = self.field(id, "pending")?;
                if f == 0 {
                    return Ok(0);
                }
                self.set(id, "pending", 0)?;
                self.set(f, "activity", self.ui.activity)?;
                self.callback(f, "onActivityCreated", "(Landroid/os/Bundle;)V", &[0])?;
                Ok(1)
            }
            "getActivity" => self.field(id, "activity"),
            "<init>" | "onActivityCreated" | "onResume" | "onPause" | "onStart" | "onStop"
            | "onDestroy" => Ok(0),
            _ => missing(c, n, s),
        }
    }
}
