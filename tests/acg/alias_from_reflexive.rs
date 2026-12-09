// `OsString::from(s)` of a String, and a program's own alias of String: std's reflexive `impl<T> From<T> for T`,
// not String's `From<&str>` (cc's `OsString::from(flag)`)
use std::ffi::OsString;

type Text = String;

fn main() {
    let t = String::from("b");
    let o = OsString::from(t);
    let u: Text = Text::from(String::from("c"));
    let flags: Vec<String> = vec!["-O2".into(), "-g".into()];
    let os: Vec<OsString> = flags.into_iter().map(|f| OsString::from(f)).collect();
    let s = String::from(String::from("d"));
    let a = OsString::from("e");
    println!("{:?} {} {:?} {} {:?}", o, u, os, s, a);
}
