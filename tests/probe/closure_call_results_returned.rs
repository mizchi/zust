// A local closure's call returned, or a call it makes on a `&mut` capture, where rustc accepts it: what the call's
// result holds is what the closure's body makes it of, not the closure's borrows of the locals it uses by value.

// (ttf-parser's `let mut parse_func = || match s.read::<Option<Offset16>>()? { .. }`: the call on the `&mut`
// capture `s` returns an `Option<Offset16>`, which holds no reference)
#[derive(Clone, Copy, Debug)]
struct Offset16(u16);
trait FromData: Sized {
    fn parse(b: &[u8]) -> Option<Self>;
}
impl FromData for u16 {
    fn parse(b: &[u8]) -> Option<u16> { Some(u16::from_be_bytes([*b.first()?, *b.get(1)?])) }
}
impl FromData for Option<Offset16> {
    fn parse(b: &[u8]) -> Option<Self> {
        let n = u16::parse(b)?;
        Some(if n == 0 { None } else { Some(Offset16(n)) })
    }
}
struct Stream<'a> { data: &'a [u8], at: usize }
impl<'a> Stream<'a> {
    fn new(data: &'a [u8]) -> Self { Stream { data, at: 0 } }
    fn read<T: FromData>(&mut self) -> Option<T> {
        let v = T::parse(self.data.get(self.at..)?)?;
        self.at += 2;
        Some(v)
    }
}
#[derive(Debug)]
enum Class<'a> { Empty, Data(&'a [u8]) }
#[derive(Debug)]
struct Lookup<'a> { a: Class<'a>, b: Class<'a> }
fn parse(data: &[u8]) -> Option<Lookup<'_>> {
    let mut s = Stream::new(data);
    let mut parse_func = || match s.read::<Option<Offset16>>()? {
        Some(offset) => Some(Class::Data(data.get(offset.0 as usize..)?)),
        None => Some(Class::Empty),
    };
    let a = parse_func()?;
    let b = parse_func()?;
    Some(Lookup { a, b })
}

// (a local closure's call as the fn's value: its result holds the parameters' borrows, not the closure's)
fn first<'a>(v: &'a [u8]) -> &'a u8 { let f = || &v[0]; f() }
fn first_of(v: &Vec<u8>) -> &u8 { let f = || v.first().unwrap(); f() }
fn as_str<'a>(s: &'a String) -> &'a str { let f = |x: &'a String| x.as_str(); f(s) }
fn with_len(data: &[u8]) -> (&[u8], usize) { let n = 3; let f = || (data, n); f() }
fn len_with(d: &[u8]) -> (usize, &[u8]) { let s = String::from("x"); let f = || (s.len(), d); f() }
fn rest<'a>(data: &'a [u8]) -> &'a [u8] { let mut at = 0; let mut f = || { at += 1; &data[at..] }; f() }
fn moved<'a>(d: &'a [u8]) -> Option<&'a u8> { let mut i = 0; let mut f = move || { i += 1; d.get(i) }; f(); f() }
fn or_err<'a>(d: &'a [u8]) -> Result<&'a u8, String> { let e = String::from("no"); let f = || d.first().ok_or(e.clone()); f() }
fn through<'a>(d: &'a [u8]) -> &'a u8 { let f = || d; let g = || &f()[1]; g() }
fn wrapped<'a>(d: &'a [u8]) -> Option<&'a u8> { let f = || d.get(1); Some(f()?) }
fn counted() -> usize { let s = String::from("ab"); let f = || s.len(); f() }

// (selfhost's `let word = |i: usize| tokens.get(i).map_or("", |&(_, a, b)| &text[a..b])` with a token table in an
// `Arc`: the closure returns a slice of the `&str` it captures, at offsets read from the table, so its call holds no
// borrow of the table; in a Box and an Rc too)
fn word_at<'a>(src: &'a str, at: usize) -> Option<&'a str> {
    let text = &src[..];
    let tokens = std::sync::Arc::new(vec![(0u8, 0usize, 1usize), (0, 1, src.len())]);
    let word = |i: usize| tokens.get(i).map_or("", |&(_, a, b)| &text[a..b]);
    let at = (at..tokens.len()).find(|&k| word(k) != "#")?;
    Some(word(at))
}
fn boxed_word<'a>(src: &'a str) -> &'a str {
    let tokens: Box<[(usize, usize)]> = vec![(0, 1)].into_boxed_slice();
    let word = |i: usize| tokens.get(i).map_or("", |&(a, b)| &src[a..b]);
    word(0)
}
fn rc_word<'a>(src: &'a str) -> &'a str {
    let tokens = std::rc::Rc::new(vec![(1usize, 2usize)]);
    let word = |i: usize| tokens.get(i).map_or("", |&(a, b)| &src[a..b]);
    word(0)
}

fn main() {
    println!("{:?}", parse(&[0, 2, 0, 0, 9]));
    println!("{:?}", parse(&[0, 0, 0, 0]));
    let v = vec![1u8, 2, 3];
    let s = String::from("xy");
    println!("{} {} {} {:?} {:?}", first(&v), first_of(&v), as_str(&s), with_len(&v), len_with(&v));
    println!("{:?} {:?} {:?} {} {:?} {}", rest(&v), moved(&v), or_err(&v), through(&v), wrapped(&v), counted());
    println!("{:?} {} {}", word_at("#ab", 0), boxed_word("xy"), rc_word("xyz"));
}
