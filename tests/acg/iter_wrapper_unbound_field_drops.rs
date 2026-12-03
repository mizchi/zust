struct D(u32);
impl Drop for D {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
struct It {
    v: Vec<(D, D)>,
}
impl Iterator for It {
    type Item = (D, D);
    fn next(&mut self) -> Option<(D, D)> {
        self.v.pop()
    }
}
struct Second {
    it: It,
}
impl Iterator for Second {
    type Item = D;
    fn next(&mut self) -> Option<D> {
        match self.it.next() {
            Some((_, v)) => Some(v),
            None => None,
        }
    }
}
struct First {
    it: It,
}
impl Iterator for First {
    type Item = D;
    fn next(&mut self) -> Option<D> {
        match self.it.next() {
            Some((k, _)) => Some(k),
            None => None,
        }
    }
}
fn pair(a: u32) -> Option<(D, D)> {
    Some((D(a), D(a + 1)))
}
fn main() {
    let s = Second { it: It { v: vec![(D(1), D(2)), (D(3), D(4))] } };
    let got: Vec<D> = s.collect();
    println!("got {}", got.len());
    let f = First { it: It { v: vec![(D(5), D(6)), (D(7), D(8))] } };
    for d in f {
        println!("first {}", d.0);
    }
    let x = match pair(20) {
        Some((_, v)) => Some(v),
        None => None,
    };
    println!("x");
    drop(x);
    let mut it = Second { it: It { v: vec![(D(30), D(31))] } };
    let a = it.next();
    println!("a");
    drop(a);
}
