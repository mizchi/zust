// char's escape iterators named as types: a glob of `core::char`, an import of one, and the path. Each is the
// iterator `escape_unicode` / `escape_debug` / `escape_default` gives (proptest's `impl Arbitrary for EscapeUnicode`)
use core::char::*;
use std::char::EscapeDefault as Default_;

fn unicode(c: char) -> EscapeUnicode {
    c.escape_unicode()
}

fn debug(c: char) -> EscapeDebug {
    c.escape_debug()
}

fn default(c: char) -> std::char::EscapeDefault {
    c.escape_default()
}

fn apply<T>(f: fn(char) -> T, c: char) -> T {
    f(c)
}

trait Width {
    fn width(&self) -> usize;
}

impl Width for EscapeUnicode {
    fn width(&self) -> usize {
        self.len()
    }
}

fn main() {
    let u: EscapeUnicode = unicode('a');
    println!("{} {}", u, u.width());
    println!("{} {}", debug('\n'), default('\t'));
    let d: Default_ = '"'.escape_default();
    println!("{d}");
    let w = apply(char::escape_unicode, 'é');
    println!("{} {}", w, w.len());
    let x: Vec<char> = apply(char::escape_debug, '"').collect();
    println!("{:?}", x);
    println!("{}", unicode('z').count());
    let mut e: core::char::EscapeUnicode = 'Q'.escape_unicode();
    println!("{:?} {:?}", e.next(), e.next());
}
