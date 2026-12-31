// SPDX-License-Identifier: GPL-3.0-or-later
//! Chooses which kernel modules go into an image, and in which order they load.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result, bail, ensure};

use crate::rename::Rename;

/// Module names are written with both `-` and `_`; the kernel treats them as the same.
pub fn canonical(name: &str) -> String {
    let name = name.rsplit('/').next().unwrap_or(name);
    name.strip_suffix(".ko").unwrap_or(name).replace('-', "_")
}

pub fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(|line| line.split('#').next().unwrap_or("").trim())
        .filter(|line| !line.is_empty())
}

/// Splits a list at its `[group]` lines. The modules before the first one are the group "".
pub fn groups(text: &str) -> Result<Vec<(String, String)>> {
    let mut groups = vec![(String::new(), String::new())];
    for line in lines(text) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
            ensure!(
                !name.is_empty() && name.chars().all(plain),
                "bad group name {line}"
            );
            ensure!(
                groups.iter().all(|(other, _)| other != name),
                "{line} is there twice"
            );
            groups.push((name.to_owned(), String::new()));
        } else if [RENAME, IDLE, HOLD, MANUAL]
            .iter()
            .any(|mark| line.starts_with(mark))
        {
            continue; // see `renames`, `idle` and `marked`
        } else if let Some((_, list)) = groups.last_mut() {
            list.push_str(line);
            list.push('\n');
        }
    }
    Ok(groups)
}

/// Starts a line that changes a string in a module: "@rename MODULE OLD NEW".
const RENAME: &str = "@rename ";

pub fn renames(text: &str) -> Result<Vec<Rename>> {
    lines(text)
        .filter_map(|line| line.strip_prefix(RENAME))
        .map(Rename::parse)
        .collect()
}

/// Starts a line that names a module whose drivers must not get any device: "@idle MODULE". It is
/// there only because another module uses its functions.
const IDLE: &str = "@idle ";

pub fn idle(text: &str) -> BTreeSet<String> {
    lines(text)
        .filter_map(|line| line.strip_prefix(IDLE))
        .map(|module| canonical(module.trim()))
        .collect()
}

/// Starts a line that names a device: "@hold DEVICE". It gets no driver from then on. If that cannot
/// be made sure, nothing of its group is loaded.
const HOLD: &str = "@hold ";

/// Starts a line that names a bus: "@manual BUS". Its devices get no driver by themselves from then on,
/// only when a program chooses one. This too must work before anything of the group is loaded.
const MANUAL: &str = "@manual ";

/// What petrel-init does before it loads one group: lines of "hold DEVICE" and "manual BUS".
pub fn marked(text: &str, group: &str) -> Vec<String> {
    let mut current = "";
    let mut found = Vec::new();
    for line in lines(text) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = name;
        } else if current == group && [HOLD, MANUAL].iter().any(|mark| line.starts_with(mark)) {
            found.push(line[1..].to_owned());
        }
    }
    found
}

/// Marks a rule that `--allow` can lift for one image. All others hold for every image.
const ALLOWABLE: &str = "@allowable ";

pub struct DenyList(Vec<String>);

impl DenyList {
    pub fn parse(text: &str, allow: Option<&str>) -> Result<Self> {
        let mut allow = allow.map(canonical);
        let mut rules = Vec::new();
        for line in lines(text) {
            let optional = line.strip_prefix(ALLOWABLE);
            let rule = canonical(optional.unwrap_or(line).trim());
            if optional.is_some() && allow.as_ref() == Some(&rule) {
                allow = None;
            } else {
                rules.push(rule);
            }
        }
        if let Some(module) = allow {
            bail!("{module} cannot be allowed: the deny list does not mark it {ALLOWABLE}");
        }
        // An empty list would silently drop the protection of the phone's storage.
        ensure!(!rules.is_empty(), "the module deny list is empty");
        Ok(Self(rules))
    }

    pub fn denies(&self, module: &str) -> bool {
        self.0.iter().any(|rule| matches(rule, module))
    }

    /// A misspelt rule protects nothing, so each must fit a module that exists.
    pub fn check(&self, available: &Available) -> Result<()> {
        for rule in &self.0 {
            ensure!(
                available.files.keys().any(|module| matches(rule, module)),
                "the deny list has {rule}, but there is no such module"
            );
        }
        Ok(())
    }
}

fn matches(rule: &str, module: &str) -> bool {
    match rule.strip_suffix('*') {
        Some(prefix) => module.starts_with(prefix),
        None => module == rule,
    }
}

pub struct Available {
    /// Canonical name to file name.
    pub files: BTreeMap<String, String>,
    dependencies: BTreeMap<String, Vec<String>>,
    soft: BTreeMap<String, Vec<String>>,
    first_stage: Vec<String>,
    second_stage: Vec<String>,
}

impl Available {
    pub fn new(
        files: impl Iterator<Item = String>,
        dep: &str,
        softdep: &str,
        first_stage: &str,
        second_stage: &str,
    ) -> Self {
        let mut dependencies = BTreeMap::new();
        for line in lines(dep) {
            if let Some((module, needs)) = line.split_once(':') {
                let needs = needs.split_whitespace().map(canonical).collect();
                dependencies.insert(canonical(module), needs);
            }
        }
        let mut soft: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for line in lines(softdep) {
            let mut words = line.split_whitespace();
            if words.next() != Some("softdep") {
                continue;
            }
            let Some(module) = words.next() else { continue };
            let mut before = false;
            for word in words {
                match word {
                    "pre:" => before = true,
                    "post:" => before = false,
                    name if before => soft
                        .entry(canonical(module))
                        .or_default()
                        .push(canonical(name)),
                    _ => {}
                }
            }
        }
        Self {
            files: files.map(|file| (canonical(&file), file)).collect(),
            dependencies,
            soft,
            first_stage: lines(first_stage).map(canonical).collect(),
            second_stage: lines(second_stage).map(canonical).collect(),
        }
    }

    /// The modules to load, in order, each after everything it needs.
    pub fn select(&self, wanted: &str, deny: &DenyList) -> Result<Vec<String>> {
        let mut roots = BTreeSet::new();
        for line in lines(wanted) {
            if line == "@first-stage" {
                // The kernel's list names storage drivers too: leave the denied ones out.
                roots.extend(self.first_stage.iter().filter(|m| !deny.denies(m)).cloned());
            } else {
                let module = canonical(line);
                ensure!(!deny.denies(&module), "{module} is asked for, but denied");
                roots.insert(module);
            }
        }

        // The kernel's own order first, for drivers that rely on it without saying so.
        let known = self.first_stage.iter().chain(&self.second_stage);
        let ordered = known.filter(|m| roots.contains(*m)).chain(&roots);
        let mut done = BTreeSet::new();
        let mut order = Vec::new();
        for module in ordered {
            self.visit(module, deny, &mut Vec::new(), &mut done, &mut order)?;
        }
        Ok(order)
    }

    fn visit(
        &self,
        module: &str,
        deny: &DenyList,
        path: &mut Vec<String>,
        done: &mut BTreeSet<String>,
        order: &mut Vec<String>,
    ) -> Result<()> {
        if done.contains(module) {
            return Ok(());
        }
        ensure!(
            !deny.denies(module),
            "{module} is denied, but needed by {}",
            path.join(" > ")
        );
        ensure!(
            self.files.contains_key(module),
            "{module} is not in this kernel's modules (needed by: {})",
            path.join(" > ")
        );
        if path.iter().any(|seen| seen == module) {
            bail!("module dependencies form a loop: {}", path.join(" > "));
        }
        path.push(module.to_owned());
        for soft in self.soft.get(module).into_iter().flatten() {
            // Soft dependencies are hints: skip the missing, the denied and the circular ones.
            let usable = self.files.contains_key(soft) && !deny.denies(soft);
            if usable && !path.contains(soft) && !self.needs(soft, module) {
                self.visit(soft, deny, path, done, order)?;
            }
        }
        let needs = self
            .dependencies
            .get(module)
            .with_context(|| format!("{module} is not in modules.dep"))?;
        for need in needs {
            self.visit(need, deny, path, done, order)?;
        }
        path.pop();
        if done.insert(module.to_owned()) {
            order.push(module.to_owned());
        }
        Ok(())
    }

    /// Whether `module` needs `other`. modules.dep already lists dependencies in full depth.
    fn needs(&self, module: &str, other: &str) -> bool {
        self.dependencies
            .get(module)
            .is_some_and(|needs| needs.iter().any(|need| need == other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn available() -> Available {
        Available::new(
            ["clk.ko", "ufs-qcom.ko", "usb.ko", "phy-a.ko", "disk.ko"]
                .into_iter()
                .map(String::from),
            "clk.ko:\nufs-qcom.ko: clk.ko\nusb.ko: phy-a.ko clk.ko\nphy-a.ko: clk.ko\ndisk.ko: ufs-qcom.ko",
            "softdep usb pre: ufs_qcom missing phy_a",
            "ufs-qcom.ko\nclk.ko",
            "usb.ko\nphy-a.ko",
        )
    }

    #[test]
    fn dependencies_come_first_and_storage_stays_out() {
        let deny = DenyList::parse("ufs-*", None).unwrap();
        let order = available()
            .select("@first-stage\nusb # comment", &deny)
            .unwrap();
        assert_eq!(order, ["clk", "phy_a", "usb"]);
    }

    #[test]
    fn splits_groups() {
        let found = groups("a # x\n\n[display]\nb\nc\n[touch]\n").unwrap();
        let expected = [("", "a\n"), ("display", "b\nc\n"), ("touch", "")];
        assert_eq!(
            found,
            expected.map(|(name, list)| (name.to_owned(), list.to_owned()))
        );
        let marked = "[a]\nb\n@rename b old new\n@idle  c-d # why\n";
        assert_eq!(groups(marked).unwrap()[1].1, "b\n");
        assert_eq!(renames(marked).unwrap().len(), 1);
        assert_eq!(idle(marked), BTreeSet::from(["c_d".to_owned()]));
        assert!(groups("[a]\n[a]\n").is_err());
        assert!(groups("[../a]\n").is_err());
    }

    #[test]
    fn refuses_denied_modules_however_they_are_reached() {
        let deny = DenyList::parse("ufs_qcom", None).unwrap();
        assert!(available().select("ufs-qcom", &deny).is_err());
        let error = available().select("disk", &deny).unwrap_err();
        assert!(error.to_string().contains("needed by disk"), "{error}");
        assert!(DenyList::parse("# nothing\n", None).is_err());
    }

    #[test]
    fn refuses_a_misspelt_rule() {
        let check = |rules| DenyList::parse(rules, None).unwrap().check(&available());
        assert!(check("ufs-qcom\nphy*").is_ok());
        let error = check("ufs-qcom\nqcom_ufs").unwrap_err();
        assert!(error.to_string().contains("qcom_ufs"), "{error}");
    }

    #[test]
    fn only_marked_rules_can_be_lifted() {
        let rules = "ufs-qcom\n@allowable phy-a\n";
        let denies = |allow| DenyList::parse(rules, allow).map(|deny| deny.denies("phy_a"));
        assert!(denies(None).unwrap());
        assert!(!denies(Some("phy-a")).unwrap());
        for wrong in ["ufs-qcom", "ufs*", "phy*", "*", ""] {
            assert!(denies(Some(wrong)).is_err(), "{wrong}");
        }
        let lifted = DenyList::parse(rules, Some("phy-a")).unwrap();
        assert!(lifted.denies("ufs_qcom"));
    }

    #[test]
    fn devices_are_held_for_their_group() {
        let list = "[a]\nb\n[c]\n@hold 1000.modem # why\n@manual rpmsg\nd\n";
        assert_eq!(marked(list, "c"), ["hold 1000.modem", "manual rpmsg"]);
        assert!(marked(list, "a").is_empty());
        assert_eq!(groups(list).unwrap()[2].1, "d\n");
    }
}
