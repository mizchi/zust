// A method of the object behind a `Box<dyn Value>` whose name a prelude impl for every Box also has
// (`impl<R: Read + ?Sized> Read for Box<R>`, `impl<W: Write + ?Sized> Write for Box<W>`): the object is no reader nor
// writer, so rustc's probe passes over those impls to Value's own method behind the Box.
use std::io::{Read, Write};
use std::ops::Deref;

trait Value {
    fn read(&self) -> u32;
    fn flush(&self) -> u32;
}

struct Number(u32);

impl Value for Number {
    fn read(&self) -> u32 {
        self.0
    }
    fn flush(&self) -> u32 {
        self.0 * 2
    }
}

fn through<T: Deref<Target = i32>>(x: &T) -> &i32 {
    x
}

fn main() {
    let v: Box<dyn Value> = Box::new(Number(10));
    println!("{} {}", v.read(), v.flush());
    let r: &Box<dyn Value> = &v;
    println!("{} {}", r.read(), r.flush());
    let mut src: Box<dyn Read> = Box::new(&b"hello"[..]);
    let mut s = String::new();
    src.read_to_string(&mut s).unwrap();
    println!("{s}");
    let mut out: Box<dyn Write> = Box::new(Vec::<u8>::new());
    out.write_all(b"x").unwrap();
    out.flush().unwrap();
    println!("{}", through(&Box::new(5)));
}
