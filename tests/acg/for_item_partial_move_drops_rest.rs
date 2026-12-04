struct D(u32);
impl Drop for D {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
fn pairs(a: u32) -> Vec<(D, D)> {
    vec![(D(a), D(a + 1)), (D(a + 2), D(a + 3)), (D(a + 4), D(a + 5))]
}
fn mixed(a: u32) -> Vec<(u32, D)> {
    vec![(a, D(a + 1)), (a + 2, D(a + 3))]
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
fn it(a: u32) -> It {
    It { v: pairs(a) }
}
fn find(a: u32) -> u32 {
    for (x, _) in it(a) {
        if x.0 == a + 2 {
            return x.0;
        }
    }
    0
}
fn main() {
    println!("-- copy bind");
    for (n, _) in mixed(10) {
        println!("n {}", n);
    }
    println!("-- ref bind");
    for (ref a, _) in pairs(20) {
        println!("a {}", a.0);
    }
    println!("-- enumerate");
    for (i, (_, b)) in pairs(30).into_iter().enumerate() {
        println!("{} {}", i, b.0);
    }
    println!("-- continue break");
    for (a, _) in it(40) {
        if a.0 == 44 {
            println!("continue");
            continue;
        }
        println!("break");
        break;
    }
    println!("-- labeled");
    'o: for (a, _) in it(50) {
        for (_, d) in it(60) {
            if d.0 == 63 {
                println!("break o {}", a.0);
                break 'o;
            }
            println!("inner {}", d.0);
        }
    }
    println!("-- return");
    println!("{}", find(70));
    println!("-- refs");
    let v = pairs(80);
    for (a, _) in &v {
        println!("r {}", a.0);
    }
    for (_, b) in v.iter() {
        println!("r {}", b.0);
    }
    drop(v);
    println!("-- option items");
    for o in vec![Some((D(90), D(91))), None, Some((D(92), D(93)))] {
        if let Some((_, y)) = o {
            println!("y {}", y.0);
        }
    }
    println!("-- nested loop scrutinee");
    let mut k = 0;
    while let Some((a, _)) = pairs(100 + k * 10).pop() {
        k += 1;
        if k == 3 {
            break;
        }
        println!("a {}", a.0);
    }
    println!("-- closure");
    let f = |p: (D, D)| {
        let (_, b) = p;
        b.0
    };
    println!("{}", f((D(130), D(131))));
    let g = || match pairs(140).pop() {
        Some((a, _)) => a.0,
        None => 0,
    };
    println!("{}", g());
    println!("-- end");
}
