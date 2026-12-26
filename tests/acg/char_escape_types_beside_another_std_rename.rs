// char's escape iterators named as types in a program whose text has another of std's renames (`fmt::Write`): a glob
// of `core::char` in a module, an import of one, and the paths, each the iterator `escape_unicode` / `escape_debug` /
// `escape_default` gives
use std::fmt::Write;

mod glob {
    use core::char::*;

    pub fn unicode(c: char) -> EscapeUnicode {
        c.escape_unicode()
    }

    pub trait Width {
        fn width(&self) -> usize;
    }

    impl Width for EscapeDebug {
        fn width(&self) -> usize {
            self.clone().count()
        }
    }
}

use glob::Width;
use std::char::EscapeDefault;

fn quoted(c: char) -> EscapeDefault {
    c.escape_default()
}

fn path_width(e: std::char::EscapeUnicode) -> usize {
    e.len()
}

fn path_debug(e: core::char::EscapeDebug) -> String {
    e.collect()
}

fn main() {
    let mut out = String::new();
    write!(out, "{} {}", glob::unicode('a'), path_width('é'.escape_unicode())).unwrap();
    println!("{out}");
    println!("{} {}", quoted('"'), path_debug('\n'.escape_debug()));
    println!("{}", '\t'.escape_debug().width());
}
