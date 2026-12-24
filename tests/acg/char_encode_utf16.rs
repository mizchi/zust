// `c.encode_utf16(&mut buf)`: one code unit below U+10000, a surrogate pair past it, at the start of buf (unicode-bidi's
// `result.extend(c.encode_utf16(&mut buf).iter())`)
fn main() {
    let mut buf = [0u16; 2];
    for c in ['a', 'é', '€', '😀', '\u{10FFFF}'] {
        let units = c.encode_utf16(&mut buf);
        println!("{:?} {:x?} {}", c, units, units.len() == c.len_utf16());
    }
    let mut out: Vec<u16> = Vec::new();
    let mut b = [0; 2];
    for c in "aé😀".chars().rev() {
        out.extend(c.encode_utf16(&mut b).iter());
    }
    println!("{:x?} {:?}", out, String::from_utf16(&out));
    let units = 'x'.encode_utf16(&mut buf);
    units[0] = 'y' as u16;
    println!("{:?}", buf);
}
