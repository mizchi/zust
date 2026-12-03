// std's fs / env / io::Error / hash (DefaultHasher is SipHash-1-3 and its values are the same as std's) / bool::then / type aliases / to_le_bytes
#![allow(deprecated)]
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher, SipHasher};
type Key = u128;
type Res<T> = Result<T, String>;
fn parse(s: &str) -> Res<i32> {
    s.parse::<i32>().map_err(|e| format!("bad {}: {}", s, e))
}
fn main() {
    // (a file of this build's own, beside the executable: the tests that build and run the probes at the same time
    // (run_examples, opt_inline, cranelift_backend) each have their own, where a fixed /tmp path was shared)
    let path = &format!("{}.txt", std::env::args().next().unwrap());
    fs::write(path, "alpha\nbeta\n").unwrap();
    let s = fs::read_to_string(path).unwrap();
    println!("{:?} {}", s, fs::read(path).unwrap().len());
    match fs::read_to_string("/nonexistent/dir/x") {
        Ok(_) => println!("?"),
        Err(e) => println!("{} | {:?}", e, e),
    }
    let r: std::io::Result<()> = Ok(());
    println!("{:?} {:?}", r, std::env::var("ZUSTC_PROBE_NOT_SET"));
    println!("{}", std::env::args().count());
    let mut h = DefaultHasher::new();
    "hello".hash(&mut h);
    42u64.hash(&mut h);
    (&[1u8, 2, 3][..]).hash(&mut h);
    let k: Key = (h.finish() as u128) << 64 | 7;
    println!("{:x}", k);
    let mut h2 = DefaultHasher::new();
    h2.write(b"abcdefghijklmnop");
    h2.write_u32(9);
    println!("{:x}", h2.finish());
    let empty = SipHasher::default();
    let mut keyed = SipHasher::new_with_keys(3, 7);
    keyed.write(b"abc");
    keyed.write(b"defghijklmnopqr");
    println!("{:x} {:x}", empty.finish(), keyed.finish());
    println!("{:?} {:?}", parse("12"), parse("x"));
    println!("{:?} {:?}", (1 < 2).then_some('y'), (1 > 2).then(|| 5));
    println!("{:?} {:?} {}", 0x1234u16.to_le_bytes(), 0x01020304u32.to_be_bytes(), u32::from_le_bytes([1, 0, 0, 0]));
    let w = b"pub fn";
    println!("{} {}", matches!(&w[..3], b"pub" | b"fn"), &w[4..] == b"fn");
    println!("{}", String::from_utf8_lossy(&[104, 105, 0xff, 33]));
    let _ = fs::remove_file(path);
}
