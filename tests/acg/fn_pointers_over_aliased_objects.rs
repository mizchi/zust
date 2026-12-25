// A fn pointer that takes or returns a trait object is one type however the object is written: a trailing comma in
// `FnMut(&[u8],)`, `io::Result<()>` or `Result<(), io::Error>`.
use std::io;

// psm's build script
pub struct ObjectReader {
    pub get_symbols: fn(buf: &[u8], f: &mut dyn FnMut(&[u8]) -> std::io::Result<()>) -> std::io::Result<bool>,
    pub is_ec: fn(&[u8]) -> bool,
}

fn read(reader: &ObjectReader) {
    let r = (reader.get_symbols)(&[4, 2], &mut |name| {
        println!("{name:?}");
        Ok(())
    });
    println!("{:?} {}", r.unwrap(), (reader.is_ec)(&[]));
}

type Handler = fn(&dyn Fn(u8) -> io::Result<u8>) -> u8;

fn four(f: &dyn Fn(u8,) -> Result<u8, io::Error>) -> u8 { f(4).unwrap() }
fn five(f: &dyn Fn(u8) -> io::Result<u8>) -> u8 { f(5).unwrap() }
fn make() -> Box<dyn Fn(u8,) -> io::Result<u8>> { Box::new(Ok) }

fn apply<T>(f: fn(&dyn Fn(u8) -> io::Result<u8>) -> T) -> T { f(&|x| Ok(x + 1)) }

fn pick(first: bool) -> Handler {
    if first {
        return four;
    }
    five
}

static TABLE: &[(&str, fn(&dyn Fn(u8,) -> Result<u8, io::Error>) -> u8)] = &[("four", four), ("five", five)];

trait Name { fn name(&self) -> String; }
impl Name for Box<dyn Fn(u8) -> io::Result<u8>> {
    fn name(&self) -> String { format!("fallible {}", self(3).unwrap()) }
}
impl Name for Box<dyn Fn(u8) -> u8> {
    fn name(&self) -> String { format!("plain {}", self(3)) }
}
fn show(x: impl Name) -> String { x.name() }

fn main() {
    read(&ObjectReader {
        get_symbols: |data: &[u8],
                      callback: &mut dyn FnMut(
            &[u8],
        )
            -> Result<(), std::io::Error>| {
            callback(data)?;
            Ok(true)
        },
        is_ec: |_| false,
    });

    println!("{} {}", apply(four), apply(five));
    println!("{} {}", pick(true)(&|x| Ok(x)), pick(false)(&|x| Ok(x)));
    let f: fn() -> Box<dyn Fn(u8) -> Result<u8, io::Error>> = make;
    println!("{}", f()(3).unwrap());
    let u: unsafe fn(&dyn Fn(u8) -> io::Result<u8>) -> u8 = four;
    println!("{} {}", unsafe { u(&|x| Ok(x * 2)) }, (four as Handler)(&|x| Ok(x * 3)));
    for (name, f) in TABLE {
        println!("{name} {}", f(&|x| Ok(x)));
    }

    let a: Box<dyn Fn(u8,) -> Result<u8, io::Error>> = Box::new(Ok);
    let b: Box<dyn Fn(u8,) -> u8> = Box::new(|x| x);
    println!("{} {}", a.name(), b.name());
    println!("{} {}", show(a), show(b));
}
