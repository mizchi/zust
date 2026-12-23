#![allow(deprecated)]
use std::num::ParseIntError;

fn read_number(s: &str) -> Result<u16, ParseIntError> {
    Ok(r#try!(s.parse()))
}

// Each recursive step adds a new binding with the same spelling. Its
// occurrence in the array should refer to the binding from that step.
macro_rules! collect {
    ([], $pattern:pat, [$($item:expr),*]) => {
        |$pattern| [$($item),*]
    };
    ([$head:tt $($more:tt)*], $pattern:pat, [$($item:expr),*]) => {
        collect!([$($more)*], ($pattern, item), [$($item,)* item])
    };
}

fn main() {
    let flatten = collect!([a b c], (), []);
    println!("{:?}", flatten(((((), 1), 2), 3)));
    println!("{} {}", read_number("23").unwrap(), read_number("-1").is_err());
}
