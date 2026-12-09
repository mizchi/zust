// A closure that passes a `&mut Tool` capture where a `&Tool` is expected and calls a `&mut self` method through it
// (`tool.args.push(..)`): a unique borrow of `*tool`, which needs no `mut tool` (cc's `push_if_supported`)
use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
struct Tool { args: Vec<OsString>, n: usize }
struct Build { k: usize }
impl Build {
    fn supported(&self, f: &OsStr, t: &Tool, key: &mut Option<usize>) -> Result<bool, ()> { *key = Some(self.k); Ok(f.len() > t.n) }
}
fn flags(build: &Build, tool: &mut Tool, key: &mut Option<usize>) {
    let mut push = |flag: Cow<'static, str>| {
        if build.supported(OsStr::new(&*flag), tool, key).unwrap_or(false) {
            tool.args.push(flag.into_owned().into());
        }
    };
    push("ab".into());
    push(format!("abc{}", 1).into());
}
fn main() {
    let mut t = Tool { args: vec![], n: 2 };
    let mut k = None;
    flags(&Build { k: 3 }, &mut t, &mut k);
    println!("{:?} {:?}", t.args, k);
}
