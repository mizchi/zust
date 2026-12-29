struct Region<'a, T> {
    d: &'a [T],
}
struct Buf<T>([T; 4]);
struct Edge<'a, T>(&'a [T]);
fn edges<'a, T: Copy>(buf: &'a mut Buf<T>, dst: &Region<'_, T>, n: usize) -> Edge<'a, T> {
    buf.0[0] = dst.d[n];
    Edge(&buf.0[..n + 1])
}
fn main() {
    let s = String::from("x");
    let t = String::from("y");
    let mut b = Buf([""; 4]);
    let a = [s.as_str()];
    let r = Region { d: &a };
    let e = edges(&mut b, &r, 0);
    drop(s);
    println!("{} {}", e.0[0], t);
}
