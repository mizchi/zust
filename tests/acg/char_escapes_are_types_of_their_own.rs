// char's EscapeDebug, EscapeDefault and EscapeUnicode are types of their own: a trait implemented for each of them
// (proptest's Arbitrary through `use core::char::*;`), with what each of char's escape methods gives
use std::char::{EscapeDebug, EscapeDefault};
use std::fmt::Display;
trait Kind {
    fn kind(&self) -> &'static str;
}
impl Kind for EscapeDebug {
    fn kind(&self) -> &'static str { "debug" }
}
impl Kind for EscapeDefault {
    fn kind(&self) -> &'static str { "default" }
}
impl Kind for std::char::EscapeUnicode {
    fn kind(&self) -> &'static str { "unicode" }
}
fn show<E: Kind + Display + Iterator<Item = char> + Clone>(e: E) -> String {
    let head = format!("{} {} {}", e.kind(), e, e.clone().count());
    format!("{} {}", head, e.collect::<String>())
}
fn main() {
    println!("{}", show('\n'.escape_debug()));
    println!("{}", show('\u{7f}'.escape_default()));
    println!("{}", show('é'.escape_unicode()));
    let f: fn(char) -> EscapeDefault = char::escape_default;
    let mut d = f('"');
    println!("{:?} {} {:?}", d.next(), d.len(), d);
    let u: std::char::EscapeUnicode = 'a'.escape_unicode();
    println!("{:?} {}", u, "a\tb".escape_debug());
}
