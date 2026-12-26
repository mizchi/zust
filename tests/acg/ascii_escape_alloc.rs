use std::ascii::{self, EscapeDefault};
use std::iter::FusedIterator;

fn fused<I: FusedIterator>(_: &I) -> &'static str { "fused" }
fn exact<I: ExactSizeIterator>(it: &I) -> usize { it.len() }

fn main() {
    let e: std::ascii::EscapeDefault = ascii::escape_default(b'\n');
    println!("{:?} {} {} {}", e, e, exact(&e), fused(&e));
    let mut q = ascii::escape_default(0x9d);
    println!("{} {:?}", q.len(), q.size_hint());
    println!("{:?} {:?}", q.next_back(), q.next());
    println!("{} {}", q, q.len());
    let rev: Vec<u8> = ascii::escape_default(b'"').rev().collect();
    println!("{:?}", String::from_utf8(rev).unwrap());
    let kept: EscapeDefault = ascii::escape_default(b'a').clone();
    println!("{:?}", kept.collect::<Vec<u8>>());
}
