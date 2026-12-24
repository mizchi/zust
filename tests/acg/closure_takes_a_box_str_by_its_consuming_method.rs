// A closure whose body calls a method of a captured `Box<str>` / `Box<[T]>` that takes the box (`into_boxed_bytes`,
// `into_string`, `into_vec`) holds it by value, and is `FnOnce` (zip's `get_or_insert_with(||
// file_comment.into_boxed_bytes())`)
struct H {
    comment: Box<str>,
    raw: Option<Box<[u8]>>,
}

impl H {
    fn fix(&mut self, s: String) {
        let old = core::mem::replace(&mut self.comment, s.into_boxed_str());
        self.raw.get_or_insert_with(|| old.into_boxed_bytes());
    }
}

fn main() {
    let mut h = H { comment: "a".into(), raw: None };
    h.fix("b".to_string());
    h.fix("c".to_string());
    println!("{} {:?}", h.comment, h.raw);
    let old: Box<str> = "b".into();
    let mut s: Option<String> = None;
    s.get_or_insert_with(|| old.into_string());
    println!("{:?}", s);
    let b: Box<[u8]> = vec![1, 2].into_boxed_slice();
    let mut o: Option<Vec<u8>> = None;
    o.get_or_insert_with(|| b.into_vec());
    println!("{:?}", o);
    let old3: Box<str> = "c".into();
    let f = || old3.into_boxed_bytes();
    println!("{:?}", f());
}
