// A borrow of a reference coerced to the type the reference has, or to a slice or `str` it derefs to, where rustc
// accepts it: `&w` with `w: &[u8]` where a `&[u8]` is expected is a reborrow of `*w`, which holds what `w` holds (the
// borrowed data), not a borrow of the local `w`.

// (yasna's `let buf = &self.buf[self.pos..]; .. Contents::Primitive(&buf)`, passed to the callback, which outlives
// the block `buf` is in)
#[derive(Debug)]
enum Contents<'a> { Primitive(&'a [u8]), Empty }
struct Reader<'a> { buf: &'a [u8], pos: usize }
impl<'a> Reader<'a> {
    fn read<T, F: FnOnce(Contents<'a>) -> Option<T>>(&mut self, callback: F) -> Option<T> {
        let result = callback({
            let buf = &self.buf[self.pos..];
            self.pos = self.buf.len();
            Contents::Primitive(&buf)
        })?;
        Some(result)
    }
}

// (returned, by itself or in a value, through a typed binding, and with a `&Vec<u8>` or a `&String` coerced to a
// `&[u8]` or a `&str`)
fn typed<'a>(d: &'a [u8]) -> &'a [u8] { let buf = &d[1..]; let r: &[u8] = &buf; r }
fn wrapped<'a>(d: &'a [u8]) -> Option<&'a [u8]> { let buf = &d[1..]; Some(&buf) }
fn same<'a>(s: &'a str) -> &'a str { let t = s; &t }
fn listed<'a>(s: &'a str) -> Vec<&'a str> { let t = s; vec![&t] }
fn of_vec<'a>(v: &'a Vec<u8>) -> &'a [u8] { let w = v; &w }
fn of_vec_wrapped<'a>(v: &'a Vec<u8>) -> Option<&'a [u8]> { let w = v; Some(&w) }
fn of_string<'a>(v: &'a String) -> Option<&'a str> { let w = v; Some(&w) }
fn after_drop<'a>(d: &'a [u8]) -> &'a [u8] {
    let buf = &d[1..];
    let r: &[u8] = &buf;
    let mut x = buf;
    x = &x[1..];
    let _ = x;
    drop(buf);
    r
}

fn main() {
    let d = [1u8, 2, 3];
    let mut r = Reader { buf: &d, pos: 1 };
    println!("{:?}", r.read(|c| match c { Contents::Primitive(b) => Some(b.len()), Contents::Empty => None }));
    println!("{:?}", r.read(|c| Some(format!("{c:?}"))));
    let v = vec![4u8, 5];
    let s = String::from("xy");
    println!("{:?} {:?} {} {:?}", typed(&d), wrapped(&d), same("q"), listed("z"));
    println!("{:?} {:?} {:?} {:?}", of_vec(&v), of_vec_wrapped(&v), of_string(&s), after_drop(&d));
}
