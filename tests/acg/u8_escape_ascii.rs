// `u8::escape_ascii` (jiff's error messages): shown with `{}`, through `Display::fmt` in a Display impl, mapped
// to chars and counted
use core::fmt::Display;
struct E(u8);
impl Display for E {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        core::fmt::Display::fmt(&self.0.escape_ascii(), f)
    }
}
fn main() {
    for b in [b'a', b'\n', b'\t', b'"', b'\\', 0x01, 0x7f, b' ', b'\''] {
        print!("[{}|{}] ", b.escape_ascii(), E(b));
    }
    println!();
    let s: String = b'\r'.escape_ascii().map(char::from).collect();
    println!("{s} {}", (b'x' as u8).escape_ascii().count());
}
