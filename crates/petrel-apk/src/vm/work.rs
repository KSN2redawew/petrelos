// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::collections::VecDeque;

pub(super) struct Frame {
    pub code: Arc<Code>,
    pub regs: Vec<i64>,
    pub pc: usize,
    pub result: i64,
}

#[derive(Default)]
struct Job {
    thread: i64,
    task: i64,
    owner: i64,
    due: i64,
    period: i64,
    wait: i64,
    locks: usize,
    join: i64,
    frames: VecDeque<Frame>,
    params: Option<i64>,
}

#[derive(Default)]
pub(super) struct Workers {
    jobs: VecDeque<Job>,
    active: Job,
    monitors: BTreeMap<i64, (i64, usize)>,
    pub until: u64,
    pub suspended: bool,
}

impl Workers {
    pub fn wake(&self, now: i64) -> Option<u64> {
        self.jobs
            .iter()
            .filter(|j| j.join == 0 || !self.jobs.iter().any(|k| k.thread == j.join))
            .filter(|j| j.wait == 0 || j.due != i64::MAX)
            .map(|j| j.due.max(now) as u64)
            .min()
    }
    pub fn roots(&self, out: &mut Vec<i64>) {
        out.extend(self.monitors.keys().copied());
        for j in &self.jobs {
            out.extend([j.thread, j.task, j.owner, j.wait, j.join]);
            out.extend(j.params);
            for f in &j.frames {
                out.extend(&f.regs);
                out.push(f.result);
            }
        }
    }
    pub fn save(&mut self, frame: Frame) {
        self.active.frames.push_back(frame);
    }
    pub fn active(&self) -> bool {
        self.active.thread != 0
    }
    pub fn cancel(&mut self, id: i64) {
        self.jobs
            .retain(|j| j.owner != id && j.task != id || !j.frames.is_empty());
        for j in self.jobs.iter_mut().chain([&mut self.active]) {
            if j.owner == id || j.task == id {
                j.period = 0;
            }
        }
    }
    pub fn monitor(&mut self, id: i64, enter: bool) -> Result<bool> {
        if id <= 0 {
            return Err(BAD.into());
        }
        let tid = self.active.thread;
        if enter {
            if self.monitors.len() >= 4096 {
                return Err("monitor limit".into());
            }
            let (owner, n) = self.monitors.entry(id).or_insert((tid, 0));
            if *owner != tid {
                if tid == 0 {
                    return Err("UI monitor contention is not supported".into());
                }
                self.suspended = true;
                return Ok(false);
            }
            *n = n.saturating_add(1);
        } else {
            let (owner, n) = self.monitors.get_mut(&id).ok_or("monitor not held")?;
            if *owner != tid {
                return Err("wrong monitor owner".into());
            }
            *n -= 1;
            if *n == 0 {
                self.monitors.remove(&id);
            }
        }
        Ok(true)
    }
}
impl Vm {
    pub(super) fn spawn(
        &mut self,
        owner: i64,
        task: i64,
        delay: i64,
        period: i64,
        params: Option<i64>,
    ) -> Result<i64> {
        if self.work.jobs.len() >= 32 {
            return Err("worker limit".into());
        }
        let thread = if self.is(owner, "Ljava/lang/Thread;")? {
            owner
        } else {
            self.alloc("Ljava/lang/Thread;")?
        };
        self.work.jobs.push_back(Job {
            owner,
            thread,
            task,
            period,
            params,
            due: self.now.saturating_add(delay.max(0)),
            ..Job::default()
        });
        Ok(thread)
    }
    pub(super) fn park(&mut self, id: i64, n: &str, delay: i64) -> Result<i64> {
        let w = &mut self.work;
        if n == "notify" || n == "notifyAll" || n == "wait" {
            let &(owner, count) = w.monitors.get(&id).ok_or("monitor not held")?;
            if owner != w.active.thread {
                return Err("wrong monitor owner".into());
            }
            if n != "wait" {
                for j in &mut w.jobs {
                    if j.wait == id {
                        j.due = self.now;
                        j.wait = 0;
                        if n == "notify" {
                            break;
                        }
                    }
                }
                return Ok(0);
            }
            if w.active() {
                w.monitors.remove(&id);
                w.active.locks = count;
                w.active.wait = id;
                w.active.join = -id;
            }
        }
        if !w.active() {
            return Err(format!("{n} on the UI thread is not supported"));
        }
        if n == "join" && id <= 0 {
            return Err(BAD.into());
        }
        if n == "join" {
            w.active.join = id;
        }
        w.active.due = if n == "wait" && delay == 0 {
            i64::MAX
        } else {
            self.now.saturating_add(delay.max(0))
        };
        w.suspended = true;
        Ok(0)
    }
    pub(super) fn workers(&mut self) -> Result<()> {
        for _ in 0..self.work.jobs.len() {
            let w = &mut self.work;
            let mut j = w.jobs.pop_front().ok_or(BAD)?;
            if j.due > self.now
                || j.join > 0 && w.jobs.iter().any(|k| k.thread == j.join)
                || j.join < 0 && w.monitors.contains_key(&-j.join)
            {
                w.jobs.push_back(j);
                continue;
            }
            if j.join < 0 {
                w.monitors.insert(-j.join, (j.thread, j.locks));
            }
            j.wait = 0;
            j.join = 0;
            w.until = self.instructions.saturating_add(
                if j.period > 0 { 800000 } else { 20000 }
                    .min(self.steps / 2)
                    .max(1) as u64,
            );
            w.active = j;
            let status = self.run_job();
            self.depth = 0;
            let w = &mut self.work;
            let mut j = std::mem::take(&mut w.active);
            if std::mem::take(&mut w.suspended) {
                w.jobs.push_back(j);
            } else {
                w.monitors.retain(|_, v| v.0 != j.thread);
                status?;
                if j.period > 0 {
                    j.due = j.due.saturating_add(j.period).max(self.now);
                    w.jobs.push_back(j);
                }
            }
        }
        Ok(())
    }
    fn run_job(&mut self) -> Result<()> {
        let j = &mut self.work.active;
        let task = j.task;
        let params = j.params;
        let mut frames = std::mem::take(&mut j.frames);
        let mut value = None;
        if frames.is_empty() {
            value = Some(if let Some(p) = params {
                self.callback(
                    task,
                    "doInBackground",
                    "([Ljava/lang/Object;)Ljava/lang/Object;",
                    &[p],
                )?
            } else {
                self.callback(task, "run", "()V", &[])?
            });
        }
        while let Some(mut f) = frames.pop_front() {
            self.depth = frames.len() + 1;
            if let Some(v) = value {
                f.result = v;
            }
            let result = self.execute(f);
            if self.work.suspended {
                self.work.active.frames.extend(frames);
                return Ok(());
            }
            value = Some(result?);
        }
        self.depth = 0;
        if params.is_some() {
            self.callback(
                task,
                "onPostExecute",
                "(Ljava/lang/Object;)V",
                &[value.ok_or(BAD)?],
            )?;
        }
        Ok(())
    }
}
