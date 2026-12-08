// #1291: a `for` loop over an owned Vec takes its buffer, whatever the elements, so that the body can assign the Vec's
// place (the loop used to index through the place, and read the new Vec after its old buffer was freed)
struct H { v: Vec<u16>, w: Vec<String> }
fn mk() -> Vec<u64> { vec![7, 8, 9] }
fn f1() -> i32 { let mut xs: Vec<i32> = vec![5, 2, 3]; let mut s = 0; for x in xs.into_iter() { xs = vec![100, 200, 300, 400]; s += x; } let _ = xs; s }
fn f2() -> i32 { let mut xs: Vec<i32> = vec![5, 2, 3]; let mut s = 0; for x in xs { xs = vec![100, 200, 300, 400]; s += x; } let _ = xs; s }
fn f3() -> i64 { let mut xs: Vec<i64> = vec![5, 2, 3]; let mut s = 0; for x in xs.into_iter() { xs = vec![100, 200, 300, 400]; s += x; } let _ = xs; s }
fn f4() -> i32 { let mut xs: Vec<i32> = vec![5, 2, 3]; let mut s = 0; for x in xs.into_iter().rev() { xs = vec![100, 200, 300]; s = s * 10 + x; } let _ = xs; s }
fn main() {
    println!("{} {} {} {}", f1(), f2(), f3(), f4());
    let mut s = 0u64;
    for x in mk() { s += x; }
    for x in vec![1u64, 2, 3].into_iter().rev() { s = s * 10 + x; }
    let v: Vec<u32> = vec![4, 5, 6, 7];
    for (i, x) in v.into_iter().enumerate() { if i == 2 { break; } s += x as u64; }
    let e: Vec<i8> = Vec::new();
    for x in e { s += x as u64; }
    let mut h = H { v: vec![1, 2, 3], w: vec!["a".to_string(), "bb".to_string(), "ccc".to_string()] };
    for x in h.v { s += x as u64; }
    h.v = vec![9];
    for t in h.w { if t.len() == 2 { break; } s += t.len() as u64; }
    h.w = vec![];
    'outer: for a in vec![1i32, 2, 3] {
        for b in vec![10i32, 20, 30] { if a * b == 40 { continue 'outer; } if a == 3 { break 'outer; } s += (a * b) as u64; }
    }
    let mut xs = vec![1u8, 2, 3];
    let mut n = 0;
    for x in xs.into_iter() { n += 1; xs = vec![x; n]; }
    xs = vec![0];
    let _ = &xs;
    println!("{s} {:?} {} {}", h.v, n, h.w.len());
}
