trait Pixel: Copy + Default {}
impl Pixel for u8 {}
struct Region<'a, T: Pixel> {
    d: &'a [T],
}
struct Buf<T>([T; 4]);
struct Edge<'a, T: Pixel>(&'a [T]);
fn edges<'a, T: Pixel>(buf: &'a mut Buf<T>, dst: &'a Region<'_, T>, n: usize) -> Edge<'a, T> {
    buf.0[0] = dst.d[n];
    Edge(&buf.0[..n + 1])
}
fn main() {
    let mut a = [7u8, 0];
    let mut b = Buf([0; 4]);
    let r = Region { d: &a };
    let e = edges(&mut b, &r, 0);
    drop(r);
    println!("{}", e.0[0]);
    a[0] = 1;
}
