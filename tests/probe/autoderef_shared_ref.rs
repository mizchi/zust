// A `str` or a slice method, a range and an element reached through `&&'a str`, `&&'a [T]` or `&Vec<&'a str>` give what
// the inner reference borrows, not the outer one's borrow
struct Words<'a> {
    all: Vec<&'a str>,
}

impl<'a> Words<'a> {
    fn first(&self) -> &'a str {
        let w = self.all[0].trim();
        w
    }
}

fn trimmed<'a>(v: Vec<&'a str>) -> &'a str {
    let t = &v[0];
    t.trim()
}

fn stored<'a>(v: Vec<&'a str>) -> &'a str {
    let t = &v[0];
    let x = t.trim();
    drop(v);
    x
}

fn range<'a>(v: Vec<&'a str>) -> &'a str {
    let t = &v[0];
    let x = &t[1..];
    x
}

fn split<'a>(v: &[&'a str]) -> Vec<&'a str> {
    let mut out = vec![];
    for t in v {
        if let Some((a, b)) = t.split_once('=') {
            out.push(a);
            out.push(b.trim());
        }
    }
    out
}

fn slice<'a>(v: Vec<&'a [u8]>) -> (&'a [u8], Option<&'a u8>, Option<&'a u8>) {
    let t = &v[0];
    let (x, y, z) = (&t[1..], t.first(), t.iter().max());
    (x, y, z)
}

fn element<'a>(v: Vec<&'a str>) -> &'a str {
    let t = &v;
    let x = t[0];
    x
}

fn nested<'a>(v: Vec<&'a [&'a str]>) -> &'a str {
    let t = &v[0];
    let x = t[1].trim();
    x
}

fn main() {
    let s = String::from(" ab ");
    println!("[{}] [{}] [{}]", trimmed(vec![&s]), stored(vec![&s]), range(vec![&s]));
    println!("{:?}", split(&["a= b", "c", "d=e"]));
    println!("{:?}", slice(vec![b"xyz"]));
    println!("[{}] [{}]", element(vec![&s]), nested(vec![&["a", " b"]]));
    println!("{}", Words { all: vec![" w "] }.first());
    // the outer borrow is over once the inner reference is copied out
    let mut v = vec!["a ", "b "];
    let t = &v;
    let x = t[0].trim();
    v.push("c");
    println!("{x} {}", v.len());
}
