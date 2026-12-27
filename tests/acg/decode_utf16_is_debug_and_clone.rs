use std::char::decode_utf16;
use std::fmt::Debug;

// std's DecodeUtf16 is Debug and Clone: proptest's `arbitrary!(DecodeUtf16<..>, ..)` needs `Self: Debug`
fn show<T: Debug>(x: &T) -> String {
    format!("{x:?}")
}

fn main() {
    let units = vec![0x48u16, 0xD800, 0x69];
    let it = decode_utf16(units.clone().into_iter());
    let copy = it.clone();
    println!("{}", show(&it));
    let all: Vec<_> = copy.map(|r| r.map_err(|e| e.unpaired_surrogate())).collect();
    println!("{all:?}");
    let mut it = decode_utf16(units);
    it.next();
    println!("{:?}", it);
}
