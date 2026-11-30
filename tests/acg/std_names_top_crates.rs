// std names the top crates use that the prelude lacked (#250): `core::panic::Location` (log's `__private_api::loc`, a
// `#[track_caller]` fn returning `Location::caller()`; defmt's `impl Format for Location`), `str::ParseBoolError`
// (defmt), and `iter::Sum` / `Product` of a program's type, which `it.sum::<T>()` calls (writeable's LengthHint,
// chrono's `Sum<&'a TimeDelta>`)
use std::iter::{Product, Sum};
use std::ops::Add;
use std::panic::Location;
use std::str::{FromStr, ParseBoolError};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Hint(usize, Option<usize>);
impl Add for Hint {
    type Output = Hint;
    fn add(self, o: Hint) -> Hint {
        Hint(self.0 + o.0, match (self.1, o.1) {
            (Some(a), Some(b)) => Some(a + b),
            _ => None,
        })
    }
}
impl Sum<Hint> for Hint {
    fn sum<I>(iter: I) -> Self
    where
        I: Iterator<Item = Hint>,
    {
        iter.fold(Hint(0, Some(0)), Add::add)
    }
}
impl Sum<usize> for Hint {
    fn sum<I>(iter: I) -> Self
    where
        I: Iterator<Item = usize>,
    {
        Hint(iter.sum::<usize>(), None)
    }
}
impl<'a> Sum<&'a Hint> for Hint {
    fn sum<I: Iterator<Item = &'a Hint>>(iter: I) -> Hint {
        iter.fold(Hint(0, Some(0)), |a, b| a + *b)
    }
}
#[derive(Debug, Clone, Copy)]
struct M(i64);
impl Product for M {
    fn product<I: Iterator<Item = M>>(iter: I) -> M {
        M(iter.fold(1, |a, m| a * m.0))
    }
}

#[track_caller]
fn loc() -> &'static Location<'static> {
    Location::caller()
}

fn record(loc: &'static Location) -> String {
    // (the file is the root's path as the compiler was given it: not printed)
    format!("{}:{} col {}", loc.file().ends_with(".rs"), loc.line(), loc.column())
}

fn main() {
    let a = loc();
    let b = Location::caller();
    println!("{} {}", format!("{}", a) == format!("{}:{}:{}", a.file(), a.line(), a.column()), a.file() == b.file());
    println!("{}", format!("{:?}", b) == format!("Location {{ file: {:?}, line: {}, column: {} }}", b.file(), b.line(), b.column()));
    println!("{} {} {} {}", a.line(), a.column(), b.line(), b.column());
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
    let hs = [Hint(1, Some(1)), Hint(2, Some(3)), Hint(4, None)];
    let by_ref: Hint = hs.iter().sum();
    println!("{:?} {:?} {:?}", hs.iter().copied().sum::<Hint>(), hs[..2].iter().copied().sum::<Hint>(), by_ref);
    println!("{:?} {} {}", [M(2), M(3), M(7)].into_iter().product::<M>(), (1..=4).sum::<i32>(), [1.5f64, 2.0].iter().sum::<f64>());
}
