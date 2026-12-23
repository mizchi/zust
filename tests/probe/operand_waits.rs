// A value read out of a place waits while the rest of its expression is evaluated: what is written to the place then
// does not change it, and a value moved out is dropped once
#[derive(Debug, Clone, Copy, PartialEq)]
struct P(i64, i64, i64);

impl P {
    fn by_value(self, k: i64) -> i64 {
        self.0 * 100 + k
    }
    fn by_ref(&self, k: i64) -> i64 {
        self.0 * 100 + k
    }
    fn next(&mut self) -> i64 {
        self.0 += 1;
        self.0
    }
}

impl std::ops::Add for P {
    type Output = i64;
    fn add(self, o: P) -> i64 {
        self.0 * 100 + o.0
    }
}

fn two(a: P, k: i64) -> i64 {
    a.0 * 100 + k
}

fn set(p: &mut P) -> i64 {
    p.0 = 1;
    4
}

struct Pair {
    a: P,
    b: Vec<i32>,
    c: Vec<i32>,
}

impl Pair {
    fn step(&mut self) -> i64 {
        two(self.a, self.a.next())
    }
}

fn copies(some: bool) {
    let p = P(7, 2, 3);
    let q = P(20, 2, 3);
    let mut v = p;
    println!("{:?}", (v, { v = q; 1 }));
    println!("{:?}", [v, { v.0 = 9; v }, { v.1 = 8; v }]);
    println!("{}", two(v, { v.0 += 2; v.0 }));
    println!("{}", two(v, set(&mut v)));
    println!("{}", v.by_value({ v = p; 1 }));
    println!("{}", v.by_value(v.next()));
    println!("{}", { v }.by_ref({ v = q; 1 }));
    println!("{}", v + { v.0 = 5; v });
    println!("{:?}", (if some { v } else { p }, { v.0 = 1; 5 }));
    let k = &{ v };
    v = p;
    println!("{k:?} {v:?}");
    { v }.1 = 4;
    unsafe { v }.0 += 1;
    println!("{v:?}");
    let r = &mut v;
    println!("{}", two(*r, set(r)));
    let mut o = Some(q);
    println!("{:?} {o:?}", (o, { o = None; 5 }));
    let mut a = vec![p, q];
    println!("{}", two(a[1], { a[1].0 = 8; 1 }));
    println!("{}", two(*a.last().unwrap(), { a.push(p); a[1].0 = 0; 1 }));
    let mut b = Box::new(p);
    println!("{}", two(*b, { b.0 = 8; 1 }));
    let raw = &mut v as *mut P;
    println!("{}", unsafe { two(*raw, set(&mut *raw)) });
    // (a receiver taken by reference is the place itself, whatever the arguments write beside it)
    let mut s = Pair { a: p, b: vec![1], c: vec![2] };
    s.b.extend_from_slice({ s.c.push(3); &s.c });
    s.b.push(s.b.len() as i32);
    println!("{} {:?}", s.step(), s.b);
}

#[derive(Debug)]
struct D(Vec<i32>);

impl Drop for D {
    fn drop(&mut self) {
        println!("drop {:?}", self.0);
    }
}

impl D {
    fn more(&self) -> D {
        D(self.0.iter().map(|x| x + 1).collect())
    }
    fn with(mut self, k: i32) -> D {
        self.0.push(k);
        self
    }
}

fn len(d: D, k: usize) -> usize {
    d.0.len() + k
}

fn moves(some: bool) {
    let mut v = vec![7, 2];
    v = { v }.to_vec();
    v = { v }.iter().map(|x| x + 1).collect();
    println!("{v:?}");
    let mut s = String::from("ab ");
    s = { s }.trim().to_string() + "c";
    println!("{s}");
    let mut d = D(vec![1]);
    d = { d }.more();
    d = (if some { d } else { D(vec![]) }).more();
    d = loop { break d; }.more();
    d = { d }.with(9);
    println!("{}", len(d, { d = D(vec![5]); 1 }));
    println!("{:?}", d.with({ d = D(vec![6]); 1 }));
    println!("{:?}", (d, { d = D(vec![7]); 1 }));
    d = D({ d }.0.iter().map(|x| x * 2).collect());
    match { d } {
        ref x => {
            d = D(vec![8]);
            println!("{x:?}");
        }
    }
    let mut t = (D(vec![1]), D(vec![2]));
    t.0 = { t.0 }.more();
    println!("{t:?}");
    for _ in 0..2 {
        d = { d }.more();
    }
    println!("end {d:?}");
}

fn main() {
    let some = std::env::args().count() > 0;
    copies(some);
    moves(some);
}
