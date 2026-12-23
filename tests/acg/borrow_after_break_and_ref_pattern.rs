// The loan a `for` loop iterates is used where the loop asks for its next item, so a `break` right after a mutation
// leaves it behind (unicode-bidi's implicit.rs); and a Copy reference bound under an explicit `&` pattern holds what
// the referent holds, not the loan of the map it was read from (fancy-regex's analyze.rs).
use std::collections::HashMap;

struct Expr(u32);

struct A<'a> {
    map: HashMap<usize, &'a Expr>,
    list: Vec<&'a Expr>,
    seen: usize,
}

impl<'a> A<'a> {
    fn visit(&mut self, e: &'a Expr) -> u32 {
        self.seen += 1;
        e.0
    }
    fn by_key(&mut self, k: usize) -> u32 {
        if let Some(&e) = self.map.get(&k) { self.visit(e) } else { 0 }
    }
    fn first(&mut self) -> u32 {
        match self.list.first() {
            Some(&e) => self.visit(e),
            None => 0,
        }
    }
}

fn main() {
    let mut stack = vec![1, 2, 3, 4];
    for (i, e) in stack.iter().enumerate().rev() {
        if *e == 2 {
            stack.truncate(i);
            break;
        }
    }
    println!("{:?}", stack);

    let mut v = vec![5, 6, 7];
    for e in &v {
        if *e == 6 {
            v.clear();
            break;
        }
    }
    println!("{:?}", v);

    let mut m = HashMap::new();
    m.insert(1, "one");
    for (k, _) in m.iter() {
        if *k == 1 {
            m.clear();
            break;
        }
    }
    println!("{}", m.len());

    let mut w = vec![1, 2, 3];
    'outer: for round in 0..3 {
        for e in w.iter() {
            if *e == 2 {
                w.push(round);
                continue 'outer;
            }
        }
    }
    println!("{:?}", w);

    let x = Expr(5);
    let y = Expr(9);
    let mut a = A { map: HashMap::new(), list: vec![&y], seen: 0 };
    a.map.insert(1, &x);
    println!("{} {} {} {}", a.by_key(1), a.by_key(2), a.first(), a.seen);

    let n = 3;
    let mut refs: Vec<&i32> = vec![&n];
    if let Some(&r) = refs.first() {
        refs.clear();
        println!("{r} {}", refs.len());
    }
}
