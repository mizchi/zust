// `usize::from(byte)` where the program also has a `From` impl for usize (the prelude's
// `From<NonZero<usize>>`, pulled in by the NonZeroUsize use below): a local that is an integer
// literal's variable is still the widening cast, so a later use fixes its type (here u8, from
// `DebugByte(byte)`), as regex-automata's `StartByteMap` Debug impl does
use std::num::NonZeroUsize;

struct DebugByte(pub u8);

fn main() {
    let map = [3u8; 256];
    let mut s = 0usize;
    for byte in 0..=255 {
        if byte > 0 {
            s += 1;
        }
        let start = map[usize::from(byte)];
        let d = DebugByte(byte);
        s += start as usize + d.0 as usize;
    }
    println!("{}", s);
    let x = 7;
    let w = u64::from(x);
    let y: u16 = x;
    println!("{} {}", w, y);
    let f = 1.5;
    let g = f64::from(f);
    let h: f32 = f;
    println!("{} {}", g, h);
    let n = NonZeroUsize::new(9).unwrap();
    println!("{}", usize::from(n));
}
