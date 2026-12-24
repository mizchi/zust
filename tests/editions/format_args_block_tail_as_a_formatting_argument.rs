// A block of a `format_args!(..)` tail alone as a formatting argument (mime_guess's build script, `uc!(s)` as
// `({ format_args!("{}({:?})", .., $s) })` inside `write!`): before the 2024 edition the tail's temporaries live to
// the end of the enclosing statement, so the text it formats is still there when the outer `write!` reads it (its
// first bytes garbage before, the buffer freed at the block's end). From 2024 they are dropped at the block's end, and
// rustc rejects it (E0716)
use std::fmt::Write;

macro_rules! uc {
    ($s:expr) => ({
        format_args!("{}({:?})", (if $s.is_ascii() { "UniCase::ascii" } else { "UniCase::unicode" }), $s)
    })
}

fn main() {
    let mut out = String::new();
    let top = "application";
    let sub = String::from("x-tar");
    write!(out, "({}, {}, {})", uc!(top), 3, 4).unwrap();
    write!(out, "[{}]", uc!(sub)).unwrap();
    // (a parenthesized one, and one beside another argument of its own statement)
    let n = 7;
    writeln!(out, " {} {}", ({ format_args!("<{:>3}>", n) }), { format_args!("{}{}", "a", n + 1) }).unwrap();
    print!("{out}");
    println!("{}", { format_args!("{}-{}", sub, top.len()) });
}
