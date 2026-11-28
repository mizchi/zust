// An adapter of a `&mut I` (std's `impl Iterator for &mut I`: `take` of the reference itself) holds the borrow of
// what it advances while it lives
struct Counter {
    n: u32,
}

impl Iterator for Counter {
    type Item = u32;
    fn next(&mut self) -> Option<u32> {
        if self.n < 10 {
            self.n += 1;
            Some(self.n)
        } else {
            None
        }
    }
}

fn main() {
    let mut c = Counter { n: 0 };
    let t = c.by_ref().take(2);
    c.n = 5;
    println!("{}", t.count());
}
