extern crate alloc;

struct SmallStr(usize);

impl From<u8> for SmallStr {
    fn from(n: u8) -> SmallStr {
        SmallStr(n as usize)
    }
}

impl From<alloc::boxed::Box<str>> for SmallStr {
    fn from(s: alloc::boxed::Box<str>) -> SmallStr {
        SmallStr(s.len())
    }
}

fn main() {
    let s = SmallStr::from(alloc::boxed::Box::<str>::from("hi"));
    println!("{}", s.0);
    let b = Box::<String>::from(String::from("abc"));
    let xs = Box::<[u8]>::from(&[3u8, 4][..]);
    println!("{} {:?}", b, xs);
}
