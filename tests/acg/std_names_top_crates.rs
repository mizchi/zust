// std names the top crates use that the prelude lacked (#250): `core::panic::Location` (log's `__private_api::loc`, a
// `#[track_caller]` fn returning `Location::caller()`; defmt's `impl Format for Location`) and `str::ParseBoolError`
// (defmt)
use std::panic::Location;
use std::str::{FromStr, ParseBoolError};

#[track_caller]
fn loc() -> &'static Location<'static> {
    Location::caller()
}

fn record(loc: &'static Location) -> String {
    format!("{}:{} col {}", loc.file(), loc.line(), loc.column())
}

fn main() {
    let a = loc();
    let b = Location::caller();
    println!("{}", a);
    println!("{:?}", b);
    println!("{}", record(loc()));
    // (one Location per place: the same reference each time round a loop)
    let mut seen = vec![];
    for _ in 0..3 {
        seen.push(loc() as *const Location as usize);
    }
    println!("{} {} {}", seen[0] == seen[1], seen[1] == seen[2], a == loc());
    let t: Result<bool, ParseBoolError> = "true".parse();
    let e = "nope".parse::<bool>();
    println!("{:?} {:?} {:?}", t, e, bool::from_str("false"));
    if let Err(e) = e {
        println!("{}", e);
    }
    let v: Vec<bool> = "true false true".split(' ').map(|s| s.parse().unwrap()).collect();
    println!("{:?}", v);
}
