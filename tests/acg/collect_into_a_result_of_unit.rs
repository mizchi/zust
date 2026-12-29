// An iterator run for its first failure: std's `impl FromIterator<()> for ()` inside a Result or an Option, whose
// error the iterator's item gives, as it does for the other collections
use std::collections::{BTreeSet, HashMap};

#[derive(Debug, PartialEq)]
enum Failure {
    Bad(u32),
}

enum Progress {
    Ok,
    Done,
}

struct Decoder {
    left: u32,
    bad: u32,
}

impl Decoder {
    fn step(&mut self) -> Result<Progress, Failure> {
        if self.left == 0 {
            return Ok(Progress::Done);
        }
        self.left -= 1;
        if self.left == self.bad {
            Err(Failure::Bad(self.left))
        } else {
            Ok(Progress::Ok)
        }
    }

    fn all(&mut self) -> (u32, Result<(), Failure>) {
        let mut steps = 0;
        let count = &mut steps;
        let once = move || {
            *count += 1;
            self.step()
        };
        let status: Result<(), _> = core::iter::repeat_with(once)
            .scan((), |(), result| match result {
                Ok(Progress::Ok) => Some(Ok(())),
                Err(failure) => Some(Err(failure)),
                Ok(Progress::Done) => None,
            })
            .fuse()
            .collect();
        if let Err(failure) = status {
            return (steps, Err(failure));
        }
        (steps, Ok(()))
    }
}

fn small(numbers: &[u32]) -> Option<()> {
    numbers.iter().map(|n| if *n < 10 { Some(()) } else { None }).collect()
}

fn main() {
    println!("{:?}", Decoder { left: 5, bad: 9 }.all());
    println!("{:?}", Decoder { left: 5, bad: 2 }.all());
    println!("{:?} {:?}", small(&[1, 2]), small(&[1, 20]));

    let numbers = [1u32, 2, 3];
    let unit = numbers
        .iter()
        .map(|n| if *n < 3 { Ok(()) } else { Err(n * 10) })
        .collect::<Result<(), _>>();
    if let Err(number) = unit {
        println!("{number}");
    }
    let map: Result<HashMap<_, _>, _> = numbers
        .iter()
        .map(|n| if *n < 2 { Ok((*n, 'a')) } else { Err(n * 11) })
        .collect();
    if let Err(number) = map {
        println!("{number}");
    }
    let set: Result<BTreeSet<_>, _> = numbers
        .iter()
        .map(|n| if *n < 4 { Ok(*n) } else { Err("large") })
        .collect();
    match set {
        Ok(set) => println!("{}", set.len()),
        Err(text) => println!("{}", text.len()),
    }
    let text: Result<String, _> = numbers
        .iter()
        .map(|n| if *n < 3 { Ok('x') } else { Err(n * 12) })
        .collect();
    if let Err(number) = text {
        println!("{number}");
    }
    let nested: Result<Option<Vec<_>>, _> = numbers
        .iter()
        .map(|n| if *n < 3 { Ok(Some(*n)) } else { Err(n * 13) })
        .collect();
    if let Err(number) = nested {
        println!("{number}");
    }
}
