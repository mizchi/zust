struct D(u32);
impl Drop for D { fn drop(&mut self) { println!("drop {}", self.0); } }
fn opt(n: u32) -> Option<(D, D)> { Some((D(n), D(n + 1))) }
fn main() {
    (if let Some((a, _)) = opt(10) { drop(a) } else {}, println!("next"));
    if let Some((a, _)) = opt(20) { drop(a); println!("body"); }
    println!("after");
    if let Some((_, b)) = opt(30) { println!("body {}", b.0); } else { println!("else"); }
    println!("done");
}
