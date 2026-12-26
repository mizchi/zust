// `Vec::splice` takes any range of usize
use std::ops::{Bound, RangeBounds};

fn cut<R: RangeBounds<usize>>(v: &mut Vec<String>, r: R) -> Vec<String> {
    v.splice(r, ["x".to_string()]).collect()
}

fn main() {
    let mut v = vec![1u32, 2, 3, 4];
    let start = 2usize;
    v.splice(start.., vec![9, 8]);
    println!("{v:?}");
    v.splice(..0, std::iter::repeat(0).take(2));
    println!("{v:?}");
    let r = 1..2;
    v.splice(r.clone(), [5, 6]);
    println!("{v:?} {r:?}");
    let out: Vec<u32> = v.splice(1..=2, [7, 7, 7]).collect();
    println!("{v:?} {out:?}");
    v.splice(..=0, []);
    v.splice((Bound::Excluded(4), Bound::Unbounded), [3]);
    println!("{v:?}");
    v.splice(.., Vec::new());
    println!("{v:?}");
    let mut name = b"hello".to_vec();
    name.splice(..2, b"JE!".iter().cloned());
    println!("{}", String::from_utf8(name).unwrap());
    let mut words = vec!["a".to_string(), "b".into(), "c".into()];
    println!("{:?} {words:?}", cut(&mut words.clone(), 1..));
    println!("{:?}", cut(&mut words, ..=1));
}
