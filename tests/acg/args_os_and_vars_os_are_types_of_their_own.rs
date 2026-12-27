// std's Args, ArgsOs, Vars and VarsOs are types of their own: a trait has an impl for each of them, and for the
// Vec's IntoIter of the same items.
use std::env::{self, Args, ArgsOs, Vars, VarsOs};
use std::ffi::OsString;

trait Name {
    fn name(&self) -> &'static str;
}

impl Name for Args {
    fn name(&self) -> &'static str {
        "Args"
    }
}

impl Name for ArgsOs {
    fn name(&self) -> &'static str {
        "ArgsOs"
    }
}

impl Name for Vars {
    fn name(&self) -> &'static str {
        "Vars"
    }
}

impl Name for VarsOs {
    fn name(&self) -> &'static str {
        "VarsOs"
    }
}

impl Name for std::vec::IntoIter<(OsString, OsString)> {
    fn name(&self) -> &'static str {
        "IntoIter"
    }
}

fn shown<T: std::fmt::Debug>(t: T) -> String {
    format!("{t:?}")
}

fn main() {
    println!("{} {}", env::args().name(), env::args_os().name());
    println!("{} {}", env::vars().name(), env::vars_os().name());
    println!("{}", env::vars_os().collect::<Vec<_>>().into_iter().name());

    let first: Option<OsString> = env::args_os().next();
    println!(
        "{} {}",
        first.is_some(),
        first == env::args().next().map(OsString::from)
    );
    println!("{} {:?}", env::args_os().len(), env::args_os().size_hint());
    println!("{} {}", env::args_os().rev().count(), env::args().rev().skip(1).count());
    println!("{}", env::args_os().skip(1).map(|a| a.len()).sum::<usize>());

    println!("{}", shown(env::args()).starts_with("Args { inner: [\""));
    println!("{}", shown(env::args_os()).starts_with("ArgsOs { inner: [\""));
    println!("{}", shown(env::vars()).starts_with("Vars { inner: ["));
    println!("{}", shown(env::vars_os()).starts_with("VarsOs { inner: ["));

    let mut n = 0;
    for (k, v) in env::vars_os() {
        n += (env::var_os(&k) == Some(v)) as usize;
    }
    println!("{}", n == env::vars_os().count() && env::vars_os().size_hint().0 <= n);
}
