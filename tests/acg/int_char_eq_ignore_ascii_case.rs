// `u8::eq_ignore_ascii_case(&self, &u8)` and char's (zerotrie's reader.rs: `b.eq_ignore_ascii_case(&c)`, b: &u8)
fn same(a: &u8, b: u8) -> bool {
    a.eq_ignore_ascii_case(&b)
}
fn main() {
    let a = b'A';
    let c = 'X';
    println!("{} {} {}", a.eq_ignore_ascii_case(&b'a'), c.eq_ignore_ascii_case(&'x'), a.eq_ignore_ascii_case(&b'B'));
    println!("{} {} {}", same(&b'z', b'Z'), same(&b'@', b'`'), same(&b'[', b'{'));
    let bytes = b"HeLLo";
    let n = bytes.iter().zip(b"hello").filter(|(x, y)| x.eq_ignore_ascii_case(y)).count();
    println!("{n} {}", 'é'.eq_ignore_ascii_case(&'É'));
}
