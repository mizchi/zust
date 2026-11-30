//! A closure passed for a type parameter the result does not name: the result still borrows the table it searches,
//! which must outlive it (E0597)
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
    let r;
    {
        let n = Table { v: vec![1, 2] };
        let s = String::from("a");
        r = n.get(|x| *x == s.len() as u32); //~ ERROR E0597
    }
    println!("{:?}", r);
}
