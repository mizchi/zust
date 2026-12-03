struct D(u32);
impl Drop for D {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
struct S {
    a: D,
    n: u32,
    b: (D, D),
}
enum E {
    A(D, D),
    B { x: D, y: (D, D) },
    C,
}
fn tup(a: u32) -> (D, D) {
    (D(a), D(a + 1))
}
fn mk(a: u32) -> S {
    S { a: D(a), n: a, b: (D(a + 1), D(a + 2)) }
}
fn en(k: u32, a: u32) -> E {
    match k {
        0 => E::A(D(a), D(a + 1)),
        1 => E::B { x: D(a), y: (D(a + 1), D(a + 2)) },
        _ => E::C,
    }
}
fn opt(a: u32) -> Option<(D, D)> {
    if a == 0 { None } else { Some((D(a), D(a + 1))) }
}
fn res(a: u32) -> Result<(D, D), D> {
    if a % 2 == 0 { Ok((D(a), D(a + 1))) } else { Err(D(a)) }
}
fn early(a: u32) -> Option<D> {
    let (x, _) = opt(a)?;
    println!("early got {}", x.0);
    Some(x)
}
fn ret_in_arm(a: u32) -> u32 {
    match en(1, a) {
        E::B { y: (_, z), .. } => {
            if z.0 > 100 {
                return z.0;
            }
            z.0 + 1
        }
        _ => 0,
    }
}
fn let_else(a: u32) -> u32 {
    let Some((_, v)) = opt(a) else {
        println!("else");
        return 0;
    };
    v.0
}
fn main() {
    println!("-- while let");
    let mut v = vec![(D(1), D(2)), (D(3), D(4)), (D(5), D(6))];
    while let Some((a, _)) = v.pop() {
        if a.0 == 3 {
            println!("continue");
            continue;
        }
        println!("got {}", a.0);
    }
    println!("-- for");
    for (_, b) in vec![(D(11), D(12)), (D(13), D(14))] {
        println!("for {}", b.0);
    }
    println!("-- break");
    let mut w = vec![(D(21), D(22)), (D(23), D(24))];
    while let Some((_, b)) = w.pop() {
        println!("b {}", b.0);
        break;
    }
    drop(w);
    println!("-- struct");
    let S { b: (_, q), .. } = mk(30);
    println!("q {}", q.0);
    println!("-- enum");
    for k in 0..3 {
        match en(k, 40 + k * 10) {
            E::A(x, _) => println!("A {}", x.0),
            E::B { y: (p, _), .. } => println!("B {}", p.0),
            E::C => println!("C"),
        }
    }
    println!("-- guard");
    for i in 0..2 {
        match tup(70 + i * 10) {
            (a, _) if a.0 == 70 => println!("first {}", a.0),
            (_, b) => println!("second {}", b.0),
        }
    }
    println!("-- try");
    let _ = early(90);
    let _ = early(0);
    println!("-- result");
    for i in 100..102 {
        match res(i) {
            Ok((_, b)) => println!("ok {}", b.0),
            Err(e) => println!("err {}", e.0),
        }
    }
    println!("-- ret");
    println!("{}", ret_in_arm(110));
    println!("{}", ret_in_arm(10));
    println!("-- let else");
    println!("{}", let_else(120));
    println!("{}", let_else(0));
    println!("-- nested value");
    let n = match (tup(130), tup(140)) {
        ((a, _), (_, d)) => a.0 + d.0,
    };
    println!("n {}", n);
    println!("-- if let chain value");
    let y = if let (Some((a, _)), k) = (opt(150), D(160)) { a.0 + k.0 } else { 0 };
    println!("y {}", y);
    println!("-- end");
}
