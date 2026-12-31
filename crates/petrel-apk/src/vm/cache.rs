// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

struct Target {
    class: String,
    virtual_call: bool,
    code: Option<Arc<Code>>,
}
#[derive(Default)]
pub(super) struct Cache {
    methods: BTreeMap<(usize, usize), Target>,
    pub literals: BTreeMap<(usize, usize), i64>,
    pub classes: Map<i64>,
}

impl Vm {
    pub(super) fn indexed_call(
        &mut self,
        key: (usize, usize),
        m: &Method,
        args: &[i64],
        virt: bool,
    ) -> Result<i64> {
        let class = if virt {
            self.obj(get(args, 0)?)?.class.as_str()
        } else {
            &m.class
        };
        let code = if let Some(hit) = self.cache.methods.get(&key)
            && hit.virtual_call == virt
            && hit.class == class
        {
            hit.code.clone()
        } else {
            let code = self.resolve_method(class, &m.name, &m.sig, virt);
            if self.cache.methods.len() < 8192 && class.len() <= 256 {
                self.cache.methods.insert(
                    key,
                    Target {
                        class: class.into(),
                        virtual_call: virt,
                        code: code.clone(),
                    },
                );
            }
            code
        };
        self.step(1)?;
        if self.depth >= 24 {
            return Err("stack depth limit".into());
        }
        self.depth += 1;
        let result = if let Some(code) = code {
            self.run(&code, args)
        } else {
            self.native(&m.class, &m.name, &m.sig, args, virt)
        };
        self.depth -= 1;
        result
    }

    pub(super) fn class_object(&mut self, ty: &str) -> Result<i64> {
        if let Some(&v) = self.cache.classes.get(ty) {
            return Ok(v);
        }
        self.charge(ty.len() * 2 + 128)?;
        let v = self.alloc("Ljava/lang/Class;")?;
        self.edit(v)?.text = ty.into();
        self.cache.classes.insert(ty.into(), v);
        Ok(v)
    }
}
