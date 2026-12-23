trait Convert<T> {
    fn cv(x: T) -> Self;
}
struct Color(u8);
struct Bold(u32);
impl Convert<u8> for Color {
    fn cv(x: u8) -> Self {
        Color(x)
    }
}
impl Convert<u32> for Bold {
    fn cv(x: u32) -> Self {
        Bold(x)
    }
}
struct Style {
    c: Option<Color>,
    b: Option<Bold>,
}
fn main() {
    let x = Some(7u8);
    let y = Some(3u32);
    let style = Style {
        c: x.map(Convert::cv),
        b: y.map(Convert::cv),
    };
    println!("{} {}", style.c.unwrap().0, style.b.unwrap().0);
}
