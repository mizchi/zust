//! A closure passed for a type parameter the result does not name still borrows what it captures until the call:
//! capturing `s` while `w = &mut s` is live is E0502
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct Table {
    v: Vec<u32>,
}

impl Table {
    fn get(&self, mut p: impl FnMut(&u32) -> bool) -> Option<&u32> {
        self.v.iter().find(|x| p(x))
    }
}

fn main() {
    let m = Table { v: vec![1, 2] };
    let mut s = String::from("a");
    let w = &mut s;
    let r = m.get(|x| s.len() as u32 == *x); //~ ERROR E0502
    w.push('c');
    println!("{:?}", r);
}
