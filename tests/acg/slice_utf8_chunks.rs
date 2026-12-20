// `<[u8]>::utf8_chunks` (jiff's strtime parser and its `Bytes` Display): the chunks of valid and invalid
// UTF-8 in a for loop, through `next`, `enumerate` and `collect`, on a subslice, and a type of the program's with
// a `valid` method beside it
fn show(bytes: &[u8]) {
    let mut parts = Vec::new();
    for chunk in bytes.utf8_chunks() {
        parts.push(format!("{:?}+{:?}", chunk.valid(), chunk.invalid()));
    }
    println!("{}", parts.join(" | "));
}
fn first(fmt: &[u8]) -> (char, usize) {
    let chunk = fmt[..fmt.len().min(4)].utf8_chunks().next().expect("non-empty");
    if chunk.valid().is_empty() {
        (char::REPLACEMENT_CHARACTER, chunk.invalid().len())
    } else {
        let ch = chunk.valid().chars().next().unwrap();
        (ch, ch.len_utf8())
    }
}
fn main_u() {
    show(b"hello");
    show(b"");
    show(b"a\xffb\xe2\x82");
    show("héllo wörld".as_bytes());
    show(b"\xf0\x9f\x98\x80x\xc3\x28y\xed\xa0\x80z");
    println!("{:?} {:?} {:?}", first(b"\xff\xfe"), first("é1".as_bytes()), first(b"%Y"));
    let chunks: Vec<_> = b"ab\x80".utf8_chunks().collect();
    println!("{}", chunks.len());
}
#[derive(Clone, Copy)]
struct Bytes<'a>(pub &'a [u8]);
struct Other;
impl Other { fn valid(&self) -> bool { true } }
impl<'a> core::fmt::Display for Bytes<'a> {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        for chunk in self.0.utf8_chunks() {
            for ch in chunk.valid().chars() {
                write!(f, "{}", ch.escape_debug())?;
            }
            for &byte in chunk.invalid() {
                write!(f, r"\x{:02x}", byte)?;
            }
        }
        Ok(())
    }
}
fn g(bytes: &[u8]) -> usize {
    let chunk = bytes.utf8_chunks().next().unwrap();
    chunk.valid().len()
}
fn h(bytes: &[u8]) -> usize {
    let it = bytes.utf8_chunks();
    let mut n = 0;
    for c in it { n += c.invalid().len(); }
    n
}
fn k(bytes: &[u8]) -> usize {
    let mut n = 0;
    for c in bytes.windows(2) { n += c.len(); }
    n
}
fn f(bytes: &[u8]) -> usize { let mut n = 0; for (i, c) in bytes.utf8_chunks().enumerate() { n += i + c.valid().len(); } n }
fn main() {
    main_u();
    println!("{}", Bytes(b"ab\xffc\n"));
    println!("{}", Other.valid());
    println!("{} {} {}", g(b"xy\xff"), h(b"a\xffb\xfe"), k(b"abc"));
    println!("{}", f(b"ab\xffc"));
}
