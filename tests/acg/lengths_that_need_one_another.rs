// Constants that need one another's value: the length of the array a `const fn` counts is a run one too
struct Table<const N: usize>([u8; N]);

const fn step(x: u64) -> u64 {
    if x % 2 == 0 { x / 2 } else { 3 * x + 1 }
}

struct Walk {
    at: u64,
    steps: usize,
}

impl Walk {
    const fn new(at: u64) -> Walk {
        Walk { at, steps: 0 }
    }

    const fn run(mut self) -> Walk {
        while self.at != 1 {
            self.at = step(self.at);
            self.steps += 1;
        }
        self
    }
}

const FIRST: usize = Walk::new(27).run().steps;

struct First {
    table: Table<FIRST>,
}

const fn sum(first: &First) -> usize {
    let mut total = 0;
    let mut k = 0;
    while k < first.table.0.len() {
        total += first.table.0[k] as usize;
        k += 1;
    }
    total + first.table.0.len()
}

const COUNTED: usize = sum(&First {
    table: Table([1; FIRST]),
});

struct Second {
    table: Table<COUNTED>,
}

fn main() {
    let second = Second {
        table: Table([7; COUNTED]),
    };
    println!("{} {}", second.table.0.len(), second.table.0[COUNTED - 1]);
    println!("{} {}", std::mem::size_of::<First>(), std::mem::size_of::<Second>());
}
