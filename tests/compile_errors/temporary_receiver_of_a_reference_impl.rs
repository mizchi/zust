struct Image {
    n: u8,
}
struct Opt<'a>(&'a Image);
trait Writable<'a> {
    fn write(self) -> Opt<'a>;
}
impl<'a> Writable<'a> for &'a Image {
    fn write(self) -> Opt<'a> {
        Opt(self)
    }
}
fn image(n: u8) -> Image {
    Image { n }
}
fn main() {
    let o = image(3).write();
    println!("{}", o.0.n);
}
