//! The constants a program's types need, an array's length or a const argument, that the evaluator does not read
//! (`{ PARAMS.modulus().as_ref().bits().div_ceil(8) as usize }`). A function that returns each is added to the program,
//! built with a value assumed for them, and its recorded instructions are run (zust_ir::interp). The program is then
//! analyzed with the values

use super::*;
use crate::ir::{Op, Recorder, interp::{Loaded, Machine}};
use crate::program::{ConstRun, ConstRuns, unread_const};

const PREFIX: &str = "__zust_const_run_";
/// The instructions the functions of one constant may run
const STEPS: u64 = 50_000_000;
/// (a constant whose value needs another's is run again with it)
const ROUNDS: usize = 8;

/// What an analysis takes out of the session, for the next one of the same source: the `extern crate` items, the error
/// of a `cfg` and whether they were checked, the preparation's count of its calls and its word for an expanded source
pub(super) type FrontState = (Vec<(usize, String)>, Option<String>, bool, u32, bool);

impl Session {
    pub(super) fn front_state(&self) -> FrontState {
        let memo = &self.sel.prep;
        (self.externs.clone(), self.cfg_err.clone(), self.cfg_checked, memo.calls(), memo.expanded)
    }

    pub(super) fn set_front_state(&mut self, (externs, cfg_err, cfg_checked, calls, expanded): FrontState) {
        (self.externs, self.cfg_err, self.cfg_checked) = (externs, cfg_err, cfg_checked);
        self.sel.prep.set_calls(calls);
        self.sel.prep.expanded = expanded;
    }

    /// The analysis again of a source whose first one (r) stopped at such a constant, once their values are found
    pub(super) fn analyze_with_constants(
        &mut self, src0: &str, r: &R<Option<Analysis>>, before: FrontState, fields: Option<&mut check_fields::Record>,
    ) -> Option<R<Option<Analysis>>> {
        let runs = ConstRuns::default().set().missing;
        let error = r.as_ref().err()?;
        if runs.is_empty() || !unread_const(error) {
            return None;
        }
        // (the programs built with assumed values are not kept)
        let prog_path = self.prog_path.take();
        let values = self.run_constants(src0, runs, &before);
        self.const_run = None;
        self.prog_path = prog_path;
        // (no value is assumed for what this thread analyzes next, where these were not found)
        ConstRuns::default().set();
        ConstRuns { known: values?, ..ConstRuns::default() }.set();
        self.set_front_state(before);
        let again = self.analyze_once(src0, fields);
        ConstRuns::default().set();
        Some(again)
    }

    /// The values, by the functions run in programs built with 1 for what is not known, and once more from 0: a constant
    /// that needs itself (`const A: isize = Foo::B as isize; enum Foo { B = A }`, E0391) gives what is assumed for it
    fn run_constants(&mut self, src0: &str, mut runs: Vec<ConstRun>, before: &FrontState) -> Option<Vec<(ConstRun, u128)>> {
        let (mut known, mut failed) = (vec![], vec![]);
        for _ in 0..ROUNDS {
            let n = failed.len();
            let (values, missing) = self.run_with(src0, &runs, 1, &known, &mut failed, before)?;
            // (one alone has no other's value to depend on; those of more stand once they give themselves again, and
            // none that did not run, or that was not known yet, had a value assumed)
            let new: Vec<ConstRun> = missing.into_iter().filter(|m| !runs.contains(m) && !failed.contains(m)).collect();
            if new.is_empty() && failed.len() == n && (runs.len() + n == 1 || values == known) {
                return (!values.is_empty() && self.settles_from_zero(src0, &runs, &values, &failed, before)).then_some(values);
            }
            runs.retain(|run| !failed.contains(run));
            runs.extend(new);
            known = values;
        }
        None
    }

    /// (each round gives those that need only what is right already: as many as the constants give all)
    fn settles_from_zero(
        &mut self, src0: &str, runs: &[ConstRun], values: &[(ConstRun, u128)], failed: &[ConstRun], before: &FrontState,
    ) -> bool {
        let mut known = vec![];
        for _ in runs {
            let mut failed = failed.to_vec();
            // (a program that 0 does not fit tells nothing)
            match self.run_with(src0, runs, 0, &known, &mut failed, before) {
                Some((again, _)) if again == values => return true,
                Some((again, _)) if again.len() == values.len() => known = again,
                _ => return true,
            }
        }
        log("the program", || "a constant needs its own value".into());
        false
    }

    /// The values the functions of `runs` give in the program built with those known, and `assumed` for the others, and
    /// the constants it had no value for
    fn run_with(
        &mut self, src0: &str, runs: &[ConstRun], assumed: u128, known: &[(ConstRun, u128)], failed: &mut Vec<ConstRun>, before: &FrontState,
    ) -> Option<(Vec<(ConstRun, u128)>, Vec<ConstRun>)> {
        self.const_run = Some(functions(runs));
        ConstRuns { known: known.to_vec(), assume: Some(assumed), failed: failed.clone(), ..ConstRuns::default() }.set();
        self.set_front_state(before.clone());
        let a = match self.analyze_once(src0, None) {
            Ok(a) => a?,
            Err(error) => {
                log("the program", || error);
                return None;
            }
        };
        let mut values = vec![];
        for (k, run) in runs.iter().enumerate() {
            ConstRuns::set_running(Some(run.clone()));
            match value_of(&a, &format!("{PREFIX}{k}")) {
                Ok(value) => {
                    log(&run.0, || value.to_string());
                    values.push((run.clone(), value));
                }
                Err(error) => {
                    log(&run.0, || error);
                    failed.push(run.clone());
                }
            }
        }
        Some((values, ConstRuns::default().set().missing))
    }
}

/// (ZUSTC_CONST_RUN_LOG: a constant's value, or why it could not be run)
fn log(what: &str, text: impl FnOnce() -> String) {
    if std::env::var_os("ZUSTC_CONST_RUN_LOG").is_some() {
        eprintln!("const run: {what}: {}", text());
    }
}

/// The functions that return the constants' values
fn functions(runs: &[ConstRun]) -> String {
    let mut text = String::new();
    for (k, (expression, length)) in runs.iter().enumerate() {
        // (`Foo as Tr::N`, a name of the program's tables)
        let path = expression.split_once(" as ").filter(|(owner, rest)| {
            rest.contains("::") && format!("{owner}{rest}").chars().all(|c| c.is_alphanumeric() || c == '_' || c == ':')
        }).and_then(|(owner, rest)| rest.rsplit_once("::").map(|(tr, name)| format!("<{owner} as {tr}>::{name}")));
        let expression = path.as_deref().unwrap_or(expression);
        let body = if *length { format!("let value: usize = {expression}; value as u128") } else { format!("({expression}) as u128") };
        text.push_str(&format!("fn {PREFIX}{k}() -> u128 {{ {body} }}\n"));
    }
    text
}

/// Runs the function
fn value_of(a: &Analysis, name: &str) -> R<u128> {
    let id = *a.prog.index.get(name).ok_or("internal: a constant's function is missing")?;
    let insts = Mutex::new(Insts::new(&a.prog));
    let mode = acg::Inline::default();
    let load = |symbol: &str| {
        // (where the prelude keeps the place of a call that may panic; a constant may read no other static)
        if let Some(c) = symbol.strip_prefix("\x01s").and_then(|ci| a.prog.consts.get(ci.parse::<usize>().ok()?)) {
            if !c.name.starts_with("__EXR_") {
                return Err(format!("the static `{}`", c.name));
            }
            let bytes = vec![0; a.prog.size_align(c.ty).0 as usize];
            return Ok(Loaded { rec: Recorder::new(vec![], vec![]), late: vec![], datas: vec![bytes], data_relocs: vec![] });
        }
        let id = symbol.strip_prefix("\x01f").and_then(|id| id.parse().ok()).ok_or_else(|| format!("a call of {symbol:?}"))?;
        let (mut c, _) = record_body(a, &insts, id, &mode)?;
        // (C's functions, `memcpy`, by their own names)
        for op in &mut c.rec.ops {
            if let Op::ImportFunction(name) = op
                && let Some(sig) = name.strip_prefix("\x01f").and_then(|id| a.prog.sigs.get(id.parse::<usize>().ok()?))
                && sig.is_extern
            {
                *name = sig.symbol.clone();
            }
        }
        if !c.data_syms.is_empty() || c.naked.is_some() {
            return Err("the address of a function or static in data".into());
        }
        Ok(Loaded { rec: c.rec, late: c.late, datas: c.datas, data_relocs: c.data_relocs })
    };
    let mut machine = Machine::new(Box::new(load), STEPS);
    let result = machine.call(&format!("\x01f{id}"), &[]).map_err(|error| {
        let insts = insts.lock().unwrap();
        let name = |symbol: &str| {
            let id = symbol.get(2..).and_then(|id| id.parse().ok()).map(|id| insts.get(id).map_or(id, |inst| inst.base));
            id.and_then(|id| a.prog.names.get(id as usize)).map_or("", String::as_str)
        };
        format!("{error}, in {}", machine.trail.iter().map(|symbol| name(symbol)).collect::<Vec<_>>().join(", called by "))
    })?;
    match result[..] {
        [value] => Ok(value),
        [low, high] => Ok(low | high << 64),
        _ => Err("internal: a constant's function without a value".into()),
    }
}
