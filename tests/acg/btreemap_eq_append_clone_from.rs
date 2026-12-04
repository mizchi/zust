use std::collections::BTreeMap;
use std::fmt::{self, Debug};
use std::io::{self, ErrorKind};

#[derive(Debug)]
struct MyErr(u8);
impl fmt::Display for MyErr {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "my error {}", self.0)
    }
}
impl std::error::Error for MyErr {}

struct Map {
    map: BTreeMap<String, u32>,
}
impl Clone for Map {
    fn clone(&self) -> Self {
        Map { map: self.map.clone() }
    }
    fn clone_from(&mut self, source: &Self) {
        self.map.clone_from(&source.map);
    }
}
impl PartialEq for Map {
    fn eq(&self, other: &Self) -> bool {
        self.map.eq(&other.map)
    }
}
impl Debug for Map {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> Result<(), fmt::Error> {
        self.map.fmt(formatter)
    }
}
impl Map {
    fn append(&mut self, other: &mut Self) {
        self.map.append(&mut other.map);
    }
}

fn mk(ks: &[(&str, u32)]) -> Map {
    Map { map: ks.iter().map(|(k, v)| (k.to_string(), *v)).collect() }
}

fn main() {
    let e = io::Error::new(ErrorKind::InvalidData, MyErr(3));
    println!("{} {:?} {:?}", e, e.kind(), e);
    let e = io::Error::new(ErrorKind::UnexpectedEof, "text");
    println!("{} {:?}", e, e.kind());
    let mut a = mk(&[("a", 1), ("c", 3)]);
    let mut b = mk(&[("b", 2), ("c", 30), ("d", 4)]);
    println!("{}", a == b);
    a.append(&mut b);
    println!("{:?} {:?} {}", a, b, b.map.len());
    let mut c = mk(&[("z", 9)]);
    c.clone_from(&a);
    println!("{:?} {} {}", c, c == a, c.eq(&a));
    let mut n = 5u32;
    n.clone_from(&7);
    let mut s = String::from("x");
    s.clone_from(&String::from("yy"));
    println!("{} {}", n, s);
    let words = "/a/b~1c/d";
    let r = words.split('/').skip(1).map(|x| x.replace("~1", "/")).try_fold(0usize, |acc, t| if t.len() < 4 { Some(acc + t.len()) } else { None });
    println!("{:?}", r);
    let r: Result<u32, String> = [1u32, 2, 3].iter().try_fold(0, |acc, x| if *x < 3 { Ok(acc + x) } else { Err(format!("bad {}", x)) });
    println!("{:?}", r);
    let mut it = [1u32, 2, 3, 4].iter();
    let r = it.try_fold(0u32, |acc, x| if *x < 3 { Some(acc + x) } else { None });
    println!("{:?} {:?}", r, it.next());
}
