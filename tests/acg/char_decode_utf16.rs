use std::char::{decode_utf16, DecodeUtf16Error};
use std::error::Error;

fn unpaired(e: &DecodeUtf16Error) -> u16 {
    e.unpaired_surrogate()
}

fn main() {
    // (an unpaired leading surrogate, a pair, and a trailing one alone)
    let units = [104u16, 0xD800, 105, 0xD83D, 0xDE00, 0xDC00];
    let v: Vec<char> = char::decode_utf16(units).map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER)).collect();
    println!("{:?}", v);
    let errs: Vec<u16> = decode_utf16(units.iter().copied()).filter_map(|r| r.err()).map(|e| unpaired(&e)).collect();
    println!("{:?}", errs);
    let e = decode_utf16(vec![0xDC00u16]).next().unwrap().unwrap_err();
    let d: &dyn Error = &e;
    println!("{} {:?} {}", e, e.clone(), d);
    let s: String = decode_utf16([0x68u16, 0xE9, 0x6C, 0x6C, 0x6F]).map(|r| r.unwrap()).collect();
    println!("{}", s);
}
