trait Tag<'a, const C: char> {
    type Item<const D: char>;
}
struct X;
impl<'a> Tag<'a, 'x'> for X {
    type Item<const D: char> = u8;
}
fn tagged<T: Tag<'static, 'x'>>() {}
fn main() {
    tagged::<X>();
    let x: <X as Tag<'static, 'x'>>::Item<'β'> = 7;
    println!("{x}");
}
