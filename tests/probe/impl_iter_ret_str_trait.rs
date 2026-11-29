// `-> impl Iterator` of a map whose closure calls a trait's method implemented for `str` on a `&String` (an OsString
// is one here): `s.as_os_str()` of clap_lex's `RawArgs::remaining`, and a program's own trait (#262)
use std::ffi::{OsStr, OsString};
trait Shout { fn shout(&self) -> String; }
impl Shout for str { fn shout(&self) -> String { self.to_uppercase() } }
struct RawArgs { items: Vec<OsString> }
struct ArgCursor { cursor: usize }
impl RawArgs {
    fn remaining<'s>(&'s self, cursor: &mut ArgCursor) -> impl Iterator<Item = &'s OsStr> {
        let remaining = self.items[cursor.cursor..].iter().map(|s| s.as_os_str());
        cursor.cursor = self.items.len();
        remaining
    }
}
fn shouted(v: &[String]) -> impl Iterator<Item = String> + '_ { v.iter().map(|s| s.shout()) }
fn main() {
    let a = RawArgs { items: vec!["bin".into(), "--flag".into(), "value".into()] };
    let mut c = ArgCursor { cursor: 1 };
    for s in a.remaining(&mut c) { println!("{:?}", s); }
    println!("{}", c.cursor);
    let w = vec!["ab".to_string(), "c".to_string()];
    println!("{:?}", shouted(&w).collect::<Vec<_>>());
    let lens: Vec<usize> = w.iter().map(|s| s.shout().len()).collect();
    println!("{:?}", lens);
}
