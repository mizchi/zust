// A `&` pattern's binding by value copies a `&'a T` out of what the scrutinee's reference points to: it holds what
// that place holds, not the loan the scrutinee is (fancy-regex 0.21's analyze.rs, `Some(&e) = self.map.get(&k)`).
// So does `Option::map` with a closure that copies the referent out (`|v| *v`) or reborrows through both shared
// references (`|v| &**v`, fancy-regex's compile.rs)
use std::collections::HashMap;

struct Expr(u32);

struct A<'a> {
    map: HashMap<usize, &'a Expr>,
    v: Vec<&'a Expr>,
    pairs: Vec<(&'a Expr, u32)>,
    n: u32,
}

impl<'a> A<'a> {
    fn visit(&mut self, e: &'a Expr) -> u32 {
        self.n += 1;
        e.0
    }
    fn by_map(&mut self, k: usize) -> u32 {
        if let Some(&e) = self.map.get(&k) { self.visit(e) } else { 0 }
    }
    fn by_vec(&mut self, k: usize) -> u32 {
        match self.v.get(k) {
            Some(&e) => self.visit(e),
            None => 0,
        }
    }
    fn by_pair(&mut self, k: usize) -> u32 {
        if let Some(&(e, m)) = self.pairs.get(k) { self.visit(e) * m } else { 0 }
    }
    fn by_map_copy(&mut self, k: usize) -> u32 {
        let t = self.map.get(&k).map(|v| *v);
        if let Some(t) = t { self.visit(t) } else { 0 }
    }
    fn by_map_reborrow(&mut self, k: usize) -> u32 {
        let t = if k == 0 { None } else { self.map.get(&k).map(|v| &**v) };
        if let Some(t) = t { self.visit(t) } else { 0 }
    }
    fn by_let(&mut self) -> u32 {
        let &e = self.v.last().unwrap();
        self.v.clear();
        self.visit(e)
    }
    fn by_loop(&mut self) -> u32 {
        let mut s = 0;
        for &e in self.v.clone().iter() {
            s += self.visit(e);
        }
        s
    }
}

fn main() {
    let (x, y) = (Expr(5), Expr(7));
    let mut a = A { map: HashMap::new(), v: vec![&x, &y], pairs: vec![(&y, 3)], n: 0 };
    a.map.insert(1, &x);
    println!("{} {} {} {}", a.by_map(1), a.by_map(2), a.by_vec(1), a.by_pair(0));
    println!("{} {} {}", a.by_map_copy(1), a.by_map_reborrow(1), a.by_map_reborrow(0));
    println!("{} {}", a.by_loop(), a.by_let());
    println!("{}", a.n);
}
