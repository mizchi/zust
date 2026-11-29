// value paths the top crates call that zustc did not resolve (#265): a std trait's method of a builtin type through
// a qualified path (bytes' `<[u8] as PartialOrd<[u8]>>::partial_cmp(self, other)`, self a `&Bytes`), i128 / u128's
// `from_str_radix` (bitflags), std paths to the prelude's items (`std::time::SystemTime::UNIX_EPOCH`),
// `io::Error::new` / `other`, `NonNull::from`, `Arc::into_raw` / `from_raw`, `fmt::Alignment`, a call through an alias
// of a primitive (`Word::from_ne_bytes`), and a derived trait's method through the type (`S::clone(&guard)`)
use std::cmp::Ordering;
use std::fmt::{self, Alignment, Write};
use std::io;
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::{Arc, RwLock};

struct Bytes(Vec<u8>);
impl Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}
impl PartialEq<[u8]> for Bytes {
    fn eq(&self, other: &[u8]) -> bool {
        <[u8] as PartialEq<[u8]>>::eq(self, other)
    }
}
impl PartialOrd<[u8]> for Bytes {
    fn partial_cmp(&self, other: &[u8]) -> Option<Ordering> {
        <[u8] as PartialOrd<[u8]>>::partial_cmp(self, other)
    }
}

struct Name(&'static str);
impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        <str as fmt::Display>::fmt(self.0, f)
    }
}

// (the fmt trait the path names, not the impl's: Debug's quotes in a Display impl; a number's LowerHex)
struct Quoted(&'static str);
impl fmt::Display for Quoted {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        <str as fmt::Debug>::fmt(self.0, f)
    }
}
struct Hex(u32);
impl fmt::Display for Hex {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        <u32 as fmt::LowerHex>::fmt(&self.0, f)
    }
}
fn fmt_err() -> Result<(), fmt::Error> {
    Err(std::fmt::Error)
}

#[derive(Debug)]
struct MyErr {
    n: u8,
}
impl fmt::Display for MyErr {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "my error {}", self.n)
    }
}
impl std::error::Error for MyErr {}

fn check(fail: bool) -> io::Result<u8> {
    if fail { Err(io::Error::new(io::ErrorKind::InvalidInput, "bad input")) } else { Ok(1) }
}

struct Padded(&'static str);
impl fmt::Display for Padded {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Some(w) = f.width() else { return f.write_str(self.0) };
        if self.0.len() >= w {
            return f.write_str(self.0);
        }
        let pad = w - self.0.len();
        let (pre, post) = match f.align().unwrap_or(Alignment::Left) {
            Alignment::Left => (0, pad),
            Alignment::Right => (pad, 0),
            Alignment::Center => (pad / 2, (pad + 1) / 2),
        };
        let fill = f.fill();
        for _ in 0..pre {
            f.write_char(fill)?;
        }
        f.write_str(self.0)?;
        for _ in 0..post {
            f.write_char(fill)?;
        }
        Ok(())
    }
}

mod slice {
    pub type Word = u64;
    pub fn pack(b: [u8; 8]) -> Word {
        Word::from_ne_bytes(b)
    }
}
type Lane = u32;

#[derive(Clone, Debug, PartialEq, PartialOrd)]
struct Data {
    v: Vec<u8>,
}

struct Inner {
    a: u8,
    b: u64,
}

// (a type parameter named as an alias of a primitive is the instance's type, not the primitive)
#[allow(non_camel_case_types)]
type Lane2 = u16;
fn make<Lane2: Default + fmt::Debug>() -> Lane2 {
    Lane2::default()
}

// (`fmt::Formatter::align(f)` by its path)
struct Aligned;
impl fmt::Display for Aligned {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let a = fmt::Formatter::align(f);
        write!(f, "{}", a.is_some())
    }
}

// (`S::clone(&make())`: the temporary lives to the end of the call's statement)
#[derive(Clone)]
struct Noisy(u8);
impl Drop for Noisy {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
fn noisy() -> Noisy {
    Noisy(7)
}
fn observe() -> u8 {
    println!("observe");
    2
}
fn consume(n: Noisy, k: u8) {
    println!("consume {} {}", n.0, k);
}

// (a receiver reached by derefs, `&Box<S>` / a guard: in place, its temporary to the end of the statement; the
// operands in their order when only the other one coerces)
#[derive(Clone, PartialEq)]
struct Loud(u8);
impl Drop for Loud {
    fn drop(&mut self) {
        println!("drop loud {}", self.0);
    }
}
fn take(n: Loud, k: u8) {
    println!("take {} {}", n.0, k);
}
fn left() -> &'static [u8] {
    println!("left");
    &[1]
}
fn right() -> &'static [u8; 1] {
    println!("right");
    &[1]
}
fn coerced() {
    take(Loud::clone(&Box::new(Loud(7))), observe());
    let m = std::sync::Mutex::new(Loud(3));
    take(Loud::clone(&m.lock().unwrap()), observe());
    println!("{}", <[u8] as PartialEq>::eq(left(), right()));
    println!("{}", Loud::eq(&Box::new(Loud(4)), &Loud(4)));
}

// (a reader whose custom Interrupted error read_to_end / bytes() read again, as std's do by kind)
struct Flaky {
    left: u8,
    hiccup: bool,
}
impl io::Read for Flaky {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.hiccup {
            self.hiccup = false;
            return Err(io::Error::new(io::ErrorKind::Interrupted, "again"));
        }
        if self.left == 0 {
            return Ok(0);
        }
        self.left -= 1;
        self.hiccup = true;
        buf[0] = b'a' + self.left;
        Ok(1)
    }
}

fn main() {
    // qualified paths of builtin types' impls
    let b = Bytes(b"hello".to_vec());
    println!("{:?} {:?} {}", b.partial_cmp(&b"help"[..]), b.partial_cmp(&b"hello"[..]), b == *&b"hello"[..]);
    println!("{:?} {:?} {}", <u32 as PartialOrd>::partial_cmp(&1, &2), <[u8] as Ord>::cmp(b"ab", b"ab"), <str as PartialEq>::eq("a", "b"));
    println!("[{}] {} {}", Name("hi"), <char as PartialOrd>::lt(&'a', &'b'), <i32 as ToString>::to_string(&-4));
    // (the block's bindings name nothing the arguments name: a later argument's own `__q` is the program's)
    let __q = 2i32;
    let __ufcs_q0 = 5i32;
    println!("{} {}", <i32 as PartialEq>::eq(&1, &__q), <i32 as PartialOrd>::lt(&__ufcs_q0, &__q));
    println!("{} {} {:?}", Quoted("a\"b"), Hex(255), fmt_err());
    // i128 / u128
    println!("{:?} {:?}", <i128>::from_str_radix("-ff", 16), u128::from_str_radix("ff", 16));
    println!("{:?} {}", i128::from_str_radix("-170141183460469231731687303715884105728", 10), u128::from_str_radix("100000000000000000000000000000000", 16).is_err());
    // std paths
    println!("{} {:?} {}", std::time::SystemTime::UNIX_EPOCH == std::time::UNIX_EPOCH, std::time::Duration::ZERO, core::time::Duration::MAX.as_secs());
    // io::Error::new
    let e = std::io::Error::new(std::io::ErrorKind::Other, "boom");
    println!("{} | {:?} | {:?} | {:?}", e, e, e.kind(), e.raw_os_error());
    let e2 = io::Error::new(io::ErrorKind::Unsupported, MyErr { n: 7 });
    println!("{} | {:?} | {:?}", e2, e2, io::Error::other(format!("no {}", 3)));
    match check(true) {
        Err(e) => println!("err: {}", e),
        Ok(v) => println!("{}", v),
    }
    // NonNull::from, Arc's raw pointers, a field through an Arc
    let x = 5u32;
    let p: NonNull<u32> = NonNull::from(&x);
    let mut y = 6i64;
    let q = NonNull::from(&mut y);
    unsafe { *q.as_ptr() += 1 };
    println!("{} {}", unsafe { *p.as_ptr() }, y);
    let a = Arc::new(Inner { a: 1, b: 2 });
    let a2 = a.clone();
    let raw = Arc::into_raw(a).cast::<()>();
    let back = unsafe { Arc::from_raw(raw.cast::<Inner>()) };
    println!("{} {} {}", back.a, back.b, Arc::strong_count(&back));
    drop(a2);
    println!("{} {}", Arc::strong_count(&back), Arc::as_ptr(&back) == raw.cast::<Inner>());
    // fmt::Alignment
    println!("[{}] [{:6}] [{:>6}] [{:*^7}] {:?}", Padded("ab"), Padded("ab"), Padded("ab"), Padded("ab"), Alignment::Center);
    // aliases of primitives
    println!("{} {} {} {:?}", slice::pack([1, 0, 0, 0, 0, 0, 0, 0]), Lane::from_be_bytes([0, 0, 1, 0]), Lane::max(3, 9), Lane::from_str_radix("ff", 16));
    // a derived trait's method through the type, the argument a guard
    let g = RwLock::new(Data { v: vec![1] });
    {
        let mut w = g.write().unwrap();
        w.v.push(2);
        let c = Data::clone(&w);
        println!("{:?} {}", c, Data::eq(&c, &w));
    }
    let r = g.read().unwrap();
    println!("{:?}", Data::partial_cmp(&r, &Data { v: vec![1, 3] }));
    println!("{:?} {:?}", make::<bool>(), Lane2::from_ne_bytes([1, 0]));
    println!("{} [{:>3}]", Aligned, Aligned);
    // (an overflow is the error at its digit, whatever follows)
    println!("{:?} {:?}", u128::from_str_radix("340282366920938463463374607431768211456?", 10), u64::from_str_radix("99999999999999999999x", 10));
    consume(Noisy::clone(&noisy()), observe());
    println!("end");
    coerced();
    // (`Layout::align(&l)` by its path: Layout's, not Formatter's)
    let layout = std::alloc::Layout::new::<u64>();
    println!("{}", std::alloc::Layout::align(&layout));
    let mut all = vec![];
    let n = io::Read::read_to_end(&mut Flaky { left: 3, hiccup: true }, &mut all);
    let bs: Vec<u8> = io::Read::bytes(Flaky { left: 2, hiccup: false }).map(|b| b.unwrap()).collect();
    println!("{:?} {:?} {:?}", n.map_err(|e| e.kind()), all, bs);
}
