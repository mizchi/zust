//! Overlap expansion of independent registry libraries and workers. Only the expansion
//! itself is speculative. The planner reads and writes all the interfaces,
//! loads proc macros and owns the workspace's cache and environment tracking.
use super::CrateSpec;
use crate::{cfg::CfgSet, macro_spans::MacroSpans, macros};
use std::{collections::HashMap, sync::mpsc, thread::JoinHandle};

const MIN_INPUT: usize = 24 * 1024;

pub(super) struct Queue {
    todo: Vec<usize>,
    jobs: usize,
    plan: Vec<Plan>,
    failure: Option<String>,
    pending: Vec<(usize, JoinHandle<Expansion>)>,
    completed: Option<(mpsc::Sender<usize>, mpsc::Receiver<usize>)>,
}

// Signal on unwind as well. Joining the worker forwards a panic to
// the planner, which would otherwise wait forever for that completion.
struct Completion(usize, mpsc::Sender<usize>);

impl Drop for Completion {
    fn drop(&mut self) {
        let _ = self.1.send(self.0);
    }
}

struct Plan {
    deps: Vec<usize>,
    rank: usize,
    weight: usize,
    done: bool,
}

pub(super) struct Expansion {
    key: String,
    result: Result<Option<String>, String>,
    has_exports: bool,
    spans: Option<MacroSpans>,
    exports: String,
    external: bool,
}

impl Queue {
    pub(super) fn new(
        order: &[usize], crates: &[CrateSpec], jobs: usize, size: impl Fn(usize) -> usize,
    ) -> Self {
        let todo = order.iter().rev().copied().collect();
        let mut plan = vec![];
        if jobs > 1 {
            // topo has already validated every dependency. If a crate
            // reaches a proc macro, even transitively, leave it in order.
            let mut indices = HashMap::new();
            for &i in order {
                indices.entry(&crates[i].name).or_insert(i);
            }
            let mut proc = vec![false; crates.len()];
            plan = crates.iter().map(|c| Plan {
                deps: c.deps.iter().map(|d| indices[d]).collect(),
                rank: 0,
                weight: 0,
                done: false,
            }).collect();
            for (rank, &i) in order.iter().enumerate() {
                plan[i].rank = rank;
                let c = &crates[i];
                proc[i] = c.proc_macro.is_some() || plan[i].deps.iter().any(|&j| proc[j]);
                // A proc-macro worker is a binary with its own main.
                // Independent registry workers have no proc macros to load.
                let registry = if c.lib { c.shared } else { c.cap_lints };
                if registry && !proc[i] && !c.test {
                    plan[i].weight = size(i);
                }
            }
        }
        Self { todo, jobs, plan, pending: vec![], failure: None, completed: None }
    }

    pub(super) fn next(&mut self) -> Option<(usize, Option<Expansion>)> {
        if self.plan.is_empty() {
            return Some((self.todo.pop()?, None));
        }
        // Start large inputs first when their interfaces are available.
        // Everything else follows the original topological order.
        if self.pending.len() < self.jobs {
            let ready = |i: usize| self.plan[i].deps.iter().all(|&j| self.plan[j].done);
            let next = self.todo.iter().enumerate()
                .filter(|&(_, &i)| self.plan[i].weight >= MIN_INPUT && ready(i))
                .max_by_key(|&(_, &i)| self.plan[i].weight)
                .map(|(pos, _)| pos)
                .or_else(|| self.todo.last().filter(|&&i| ready(i)).map(|_| self.todo.len() - 1));
            if let Some(pos) = next {
                let i = self.todo.remove(pos);
                // The caller finishes i before asking for more work,
                // unless it hands the expansion back to us in start().
                self.plan[i].done = true;
                return Some((i, None));
            }
        }
        if self.pending.is_empty() {
            debug_assert!(self.todo.is_empty());
            return None;
        }
        // A slow first worker must not hold up the dependents of a
        // quicker one. Ignore completions already joined by failed().
        let rx = &self.completed.as_ref().unwrap().1;
        let pos = loop {
            let done = rx.recv().unwrap();
            if let Some(pos) = self.pending.iter().position(|&(i, _)| i == done) {
                break pos;
            }
        };
        let (i, task) = self.pending.remove(pos);
        self.plan[i].done = true;
        Some((i, Some(task.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))))
    }

    // The first diagnostic is the one serial expansion would have
    // reported. Discard all later work but finish every earlier crate.
    pub(super) fn failed(&mut self, i: usize, error: String) {
        self.failure = Some(error);
        if self.plan.is_empty() {
            self.todo.clear();
            return;
        }
        let earlier = |j: usize| self.plan[j].rank < self.plan[i].rank;
        self.todo.retain(|&j| earlier(j));
        for pos in (0..self.pending.len()).rev() {
            if !earlier(self.pending[pos].0) {
                let _ = self.pending.remove(pos).1.join();
            }
        }
    }

    pub(super) fn finish(mut self) -> Result<(), String> {
        self.failure.take().map_or(Ok(()), Err)
    }

    pub(super) fn start(
        &mut self, i: usize, key: &str, input: &str, cfg: &CfgSet, module: Option<&str>, spans: &Option<MacroSpans>,
    ) -> bool {
        if self.plan.is_empty() || self.plan[i].weight < MIN_INPUT {
            return false;
        }
        let (key, input, cfg, module, mut spans) = (key.to_owned(), input.to_owned(), cfg.clone(), module.map(str::to_owned), spans.clone());
        let tx = self.completed.get_or_insert_with(mpsc::channel).0.clone();
        let task = std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(move || {
            let _done = Completion(i, tx);
            let mut exports = String::new();
            let ((result, reads), used_out_dir) = crate::cfg::recording_out_dir_read(true, || {
                crate::cfg::recording_env_reads(|| {
                    macros::expand_workspace(&input, &cfg, &[], module.as_deref(), spans.as_mut(), &mut exports)
                })
            });
            let has_exports = macros::EXPORTED.with(|c| !c.borrow().is_empty());
            Expansion { key, result, has_exports, spans, exports, external: !reads.is_empty() || used_out_dir }
        });
        let Ok(handle) = task else { return false };
        self.pending.push((i, handle));
        self.plan[i].done = false;
        true
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        // On a planning or expansion error no worker may outlive the build.
        for (_, worker) in self.pending.drain(..) {
            let _ = worker.join();
        }
    }
}

impl Expansion {
    // Re-plan against the committed interfaces. Any environment reads
    // must run again on the planner for its thread-local dependency log.
    pub(super) fn reusable(&self, key: &str) -> bool {
        !self.external && self.key == key
    }

    pub(super) fn finish(
        self, input: &str, cfg: &CfgSet, spec: &CrateSpec, spans: &mut Option<MacroSpans>, exports: &mut String,
    ) -> (Result<Option<String>, String>, bool) {
        if std::env::var_os("ZUSTC_PAR_EXPAND_VERIFY").is_some() {
            let name = spec.name.as_str();
            let expected = macros::expand_workspace(input, cfg, &[], spec.lib.then_some(name), spans.as_mut(), exports);
            let has_exports = macros::EXPORTED.with(|c| !c.borrow().is_empty());
            assert!(self.result == expected && self.spans == *spans && self.exports == *exports
                && self.has_exports == has_exports, "different expansion of {name}");
            eprintln!("  verified concurrent expansion of {name}");
        }
        *spans = self.spans;
        *exports = self.exports;
        (self.result, self.has_exports)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(workspace: &str, sizes: &[usize]) -> Queue {
        let file = std::env::temp_dir().join(format!("zust-expand-{}-{}.txt", std::process::id(), sizes.len()));
        std::fs::write(&file, workspace).unwrap();
        let mut crates = super::super::read_workspace(&file).unwrap();
        std::fs::remove_file(file).unwrap();
        for c in &mut crates { c.shared = true; }
        let order = super::super::topo(&crates, &super::super::crate_indices(&crates)).unwrap();
        Queue::new(&order, &crates, 2, |i| sizes[i] * MIN_INPUT)
    }

    #[test]
    fn dependency_waits_for_finished_expansion_and_proc_macros_stay_serial() {
        let mut q = queue("lib a a.rs\nlib b b.rs a\nlib c c.rs\nlib p p.rs pm=p.so\nlib d d.rs p\nlib e e.rs d",
            &[2, 3, 1, 4, 5, 6]);
        let cfg = CfgSet::default();
        assert_eq!(q.next().unwrap().0, 0);
        let input = "macro_rules! n { () => { 42 } } pub fn n() -> u32 { n!() }";
        assert!(q.start(0, "a", input, &cfg, Some("a"), &None));
        assert_eq!(q.next().unwrap().0, 2);
        let (i, result) = q.next().unwrap();
        assert_eq!(i, 0);
        let done = result.unwrap();
        assert!(done.reusable("a") && !done.reusable("b"));
        assert!(done.result.unwrap().unwrap().contains("42"));
        assert_eq!(q.next().unwrap().0, 1);
        for i in 3..6 {
            assert_eq!(q.next().unwrap().0, i);
            assert!(!q.start(i, "key", input, &cfg, Some("later"), &None));
        }
        assert!(q.next().is_none());
        q.finish().unwrap();
    }

    #[test]
    fn registry_worker_can_finish_before_an_earlier_library() {
        let mut q = queue("lib a a.rs\nbin worker w.rs cap-lints=allow\nbin local app.rs", &[2, 1, 3]);
        let (tx, rx) = mpsc::channel();
        assert_eq!(q.next().unwrap().0, 0);
        // Hold the library until the planner collects the binary.
        q.pending.push((0, std::thread::spawn(move || {
            rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            Expansion { key: "a".into(), result: Ok(None), has_exports: false,
                spans: None, exports: String::new(), external: false }
        })));
        assert_eq!(q.next().unwrap().0, 1);
        let cfg = CfgSet::default();
        assert!(q.start(1, "worker", "fn main() {}", &cfg, None, &None));
        let (i, result) = q.next().unwrap();
        assert_eq!(i, 1);
        assert!(result.unwrap().result.is_ok());
        tx.send(()).unwrap();
        let (i, _) = q.next().unwrap();
        assert_eq!(i, 2);
        assert!(!q.start(i, "local", "fn main() {}", &cfg, None, &None));
    }

    #[test]
    fn earliest_error_wins_even_when_largest_crate_runs_first() {
        let mut q = queue("lib a a.rs\nlib b b.rs\nlib c c.rs\nlib d d.rs c", &[1, 2, 3, 4]);
        assert_eq!(q.next().unwrap().0, 2);
        q.failed(2, "third".into());
        assert_eq!(q.next().unwrap().0, 1);
        assert!(q.start(1, "b", "fn f() {}", &CfgSet::default(), Some("b"), &None));
        assert_eq!(q.next().unwrap().0, 0);
        q.failed(0, "first".into());
        assert!(q.next().is_none());
        assert_eq!(q.finish().unwrap_err(), "first");
    }
}
