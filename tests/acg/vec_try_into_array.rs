// A Vec into an array by `try_into` / `<[T; N]>::try_from` (aho-corasick's `<[Vec<PatternID>; BUCKETS]>::try_from(
// vec![vec![]; BUCKETS])`): the elements moved into the array when the length is N, else the Vec back
use std::convert::{TryFrom, TryInto};
const B: usize = 3;
fn main() {
    let buckets = <[Vec<u32>; B]>::try_from(vec![vec![]; B]).unwrap();
    println!("{:?}", buckets);
    let a: [u8; 2] = <[u8; 2]>::try_from(vec![1u8, 2]).unwrap();
    let e = <[u8; 2]>::try_from(vec![1u8, 2, 3]);
    println!("{:?} {:?}", a, e);
    let s: [String; 2] = vec!["x".to_string(), "yz".to_string()].try_into().unwrap();
    let back: Result<[String; 3], Vec<String>> = vec!["p".to_string()].try_into();
    println!("{:?} {:?}", s, back);
    let mut n = 0;
    for v in <[Vec<String>; 2]>::try_from(vec![vec!["a".to_string()], vec![]]).unwrap() {
        n += v.len();
    }
    println!("{}", n);
}
