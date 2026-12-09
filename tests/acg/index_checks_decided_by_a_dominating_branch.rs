// Index checks a dominating branch has already decided (-O folds them, crates/clif/src/known_branches.rs; opt_inline
// builds this with -O and compares the output): the same index checked again in one loop body (nbody's step), a check
// under `if i < v.len()` and under the else of `if i >= v.len()`, and one that only one arm of an `if` decides, which
// stays a check on the path past the `if`
#[derive(Clone, Copy)]
struct Body {
    p: [f64; 3],
    v: [f64; 3],
    m: f64,
}

fn step(bs: &mut Vec<Body>, dt: f64) {
    let n = bs.len();
    for i in 0..n {
        for j in i + 1..n {
            let mut d = [0.0; 3];
            for k in 0..3 {
                d[k] = bs[i].p[k] - bs[j].p[k];
            }
            let (mi, mj) = (bs[i].m, bs[j].m);
            for k in 0..3 {
                bs[i].v[k] -= d[k] * mj * dt;
                bs[j].v[k] += d[k] * mi * dt;
            }
        }
    }
}

fn get_or(v: &[u32], i: usize, or: u32) -> u32 {
    if i < v.len() { v[i] + v[i] } else { or }
}

fn get_else(v: &[u32], i: usize) -> u32 {
    if i >= v.len() { 0 } else { v[i] * 3 }
}

fn one_arm(v: &[u32], i: usize, j: usize, first: bool) -> u32 {
    let a = if first { v[i] } else { v[j] };
    a + v[i] + v[j]
}

fn main() {
    let mut bs: Vec<Body> = (0..4)
        .map(|i| {
            let f = i as f64;
            Body { p: [f, f * 2.0, -f], v: [0.0; 3], m: 1.0 + f }
        })
        .collect();
    for _ in 0..10 {
        step(&mut bs, 0.01);
    }
    for b in &bs {
        println!("{:.6} {:.6} {:.6}", b.v[0], b.v[1], b.v[2]);
    }
    let v = [4u32, 5, 6];
    println!("{} {} {} {}", get_or(&v, 1, 9), get_or(&v, 3, 9), get_else(&v, 2), get_else(&v, 7));
    println!("{} {}", one_arm(&v, 0, 2, true), one_arm(&v, 2, 1, false));
}
