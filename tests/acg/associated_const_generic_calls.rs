struct Label<const N: usize>([u8; N]);
struct Size;
impl Size {
    const fn add_one(n: usize) -> usize { n + 1 }
    const fn text_len(text: &str) -> usize { text.len() + (text.as_bytes()[0] == b'x') as usize }
}
static TAIL: Label<{ Size::add_one(2) }> = Label([21, 22, 23]);
static HEAD: Label<{ Size::text_len(concat!(stringify!(x), "y")) }> = Label([31, 32, 33]);
fn main() {
    println!("{} {}", TAIL.0[2], HEAD.0[2]);
}
