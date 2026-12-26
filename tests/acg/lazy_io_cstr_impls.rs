use std::cell::LazyCell;
use std::ffi::{CStr, CString};
use std::io::{self, BufRead, Read};
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

#[derive(Default, Debug)]
struct Conf {
    n: u32,
}

fn lines_of<B: BufRead>(lines: io::Lines<B>) -> Vec<String> {
    lines.map(|l| l.unwrap()).collect()
}

fn main() {
    // io's Lines, Bytes and Chain, named by their paths
    let lines: io::Lines<&[u8]> = b"a\nb\r\nc".as_slice().lines();
    println!("{:?}", lines);
    println!("{:?}", lines_of(lines));
    let bytes: io::Bytes<&[u8]> = b"xy".as_slice().bytes();
    println!("{:?}", bytes);
    println!("{:?}", bytes.map(|b| b.unwrap()).collect::<Vec<u8>>());
    let mut chain: io::Chain<&[u8], &[u8]> = b"ab".as_slice().chain(b"cd".as_slice());
    println!("{:?}", chain);
    let mut text = String::new();
    chain.read_to_string(&mut text).unwrap();
    println!("{} {:?}", text, chain.get_ref());
    let mut halves = b"1".as_slice().chain(b"23".as_slice());
    let mut buf = Vec::new();
    halves.read_until(b'3', &mut buf).unwrap();
    println!("{:?} {:?}", buf, halves.into_inner());
    // (an iterator's chain is still Iterator's)
    let v: Vec<u64> = (0..2u64).chain(vec![9]).chain([4, 5]).collect();
    println!("{:?}", v);

    // the lazy cells' DerefMut, Default and From
    let mut l: LazyLock<i32> = LazyLock::default();
    *l += 5;
    println!("{}", *l);
    let f: LazyLock<String, fn() -> String> = LazyLock::from(String::from("ready"));
    println!("{} {:?}", *f, LazyLock::get(&f));
    let c: LazyCell<Vec<i32>> = Default::default();
    println!("{:?}", *c);
    let g: LazyCell<i32, fn() -> i32> = 7.into();
    println!("{} {:?}", *g, LazyCell::get(&g));
    let conf: LazyCell<Conf> = LazyCell::default();
    println!("{:?} {}", *conf, Conf::default().n);

    // Default of a pinned Rc / Arc
    let p: Pin<Rc<i32>> = Default::default();
    let q: Pin<Arc<String>> = Pin::default();
    println!("{} {:?}", p, q);

    // C strings: Default and FromStr
    let e: &CStr = Default::default();
    println!("{:?} {}", e, e.to_bytes().len());
    let d: Box<CStr> = Default::default();
    println!("{:?}", d);
    let s: CString = "hi".parse().unwrap();
    println!("{:?} {:?}", s, s.as_c_str());
    let err = "a\0b".parse::<CString>().unwrap_err();
    println!("{:?} {}", err, err.nul_position());

    // a PathBuf's IntoIterator by reference
    let pb = PathBuf::from("a/b/c");
    for x in &pb {
        print!("{:?} ", x);
    }
    println!();
}
