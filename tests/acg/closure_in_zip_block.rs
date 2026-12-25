fn show<I: IntoIterator<Item = (u32, u32, u32)>>(it: I) {
    for (a, b, c) in it {
        println!("{} {} {}", a, b, c);
    }
}
macro_rules! flatten {
    () => {{
        |((a, b), c)| (a, b, c)
    }};
}
fn plot<X, Y, Z>(x: X, y: Y, z: Z)
where
    X: IntoIterator<Item = u32>,
    Y: IntoIterator<Item = u32>,
    Z: IntoIterator<Item = u32>,
{
    show(({ std::iter::IntoIterator::into_iter(x) }).zip(y).zip(z).map(flatten!()));
}
fn main() {
    plot(vec![1], vec![2], vec![3]);
}
