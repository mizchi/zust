//! A program's own `iter` whose result borrows its receiver (`-> std::slice::Iter<'_, u32>`): the loop holds the loan,
//! and a `&mut` use of the receiver inside it is E0502.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct Table {
    data: Vec<u32>,
}

impl Table {
    fn iter(&self) -> std::slice::Iter<'_, u32> {
        self.data.iter()
    }
    fn push(&mut self, x: u32) {
        self.data.push(x);
    }
}

fn main() {
    let mut t = Table { data: vec![1, 2] };
    for x in t.iter() {
        t.push(*x); //~ ERROR E0502
    }
}
