// std's adapters named with std's parameters over a type whose impls of two traits give it an `Item` (#266, from
// CodeRabbit's review of #436): Copied's / Peekable's item is the Iterator impl's, not the other trait's
use std::iter::{Copied, Peekable};

trait Other {
    type Item;
    fn other(&self) -> Self::Item;
}

struct Counter {
    n: usize,
}

impl Other for Counter {
    type Item = u16;
    fn other(&self) -> u16 {
        7
    }
}

static DATA: [u8; 3] = [10, 20, 30];

impl Iterator for Counter {
    type Item = &'static u8;
    fn next(&mut self) -> Option<&'static u8> {
        let r = DATA.get(self.n);
        self.n += 1;
        r
    }
}

fn make() -> Copied<Counter> {
    Counter { n: 0 }.copied()
}

struct Ahead {
    it: Peekable<Counter>,
}

fn main() {
    let c = Counter { n: 0 };
    println!("{} {:?}", c.other(), make().collect::<Vec<u8>>());
    let mut a = Ahead { it: Counter { n: 1 }.peekable() };
    let first = a.it.peek().copied();
    println!("{:?} {:?}", first, a.it.collect::<Vec<&u8>>());
}
