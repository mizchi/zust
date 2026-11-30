// Constant rvalues returned as `&'static` (#433): rustc promotes `&[1, 2, 3]`, `&5`, `&(1, 2)`, a struct literal,
// `&None`, `&[x; N]` and literals with strings in them to static data. Two fns whose data differ only in the strings
// they point to stay two
#[derive(Debug)]
struct P {
    x: u32,
    y: [u8; 4],
}
#[derive(Debug)]
struct Named {
    name: &'static str,
    n: u32,
}
#[derive(Debug)]
enum E {
    A(&'static str),
    B(u8),
}

fn arr() -> &'static [i32; 3] {
    &[1, 2, 3]
}
fn slice() -> &'static [i32] {
    &[4, 5, 6]
}
fn five() -> &'static i32 {
    &5
}
fn pair() -> &'static (u8, u16) {
    &(1, 2)
}
fn lit_struct() -> &'static P {
    &P { x: 9, y: [3; 4] }
}
fn none() -> &'static Option<u8> {
    &None::<u8>
}
fn some() -> &'static Option<u8> {
    &Some(7)
}
fn rep() -> &'static [u16; 5] {
    &[0xabcd; 5]
}
fn strs() -> &'static [&'static str] {
    &["a", "bc"]
}
fn str_ref() -> &'static &'static str {
    &"xyz"
}
fn a() -> &'static [&'static str] {
    &["a"]
}
fn b() -> &'static [&'static str] {
    &["b"]
}
fn named() -> &'static Named {
    &Named { name: "nm", n: 4 }
}
fn ea() -> &'static E {
    &E::A("ea")
}
fn eb() -> &'static E {
    &E::B(9)
}
fn some_str() -> &'static Option<&'static str> {
    &Some("s")
}
fn bytes() -> &'static &'static [u8; 3] {
    &b"abc"
}
fn chars() -> &'static [char] {
    &['a', 'β', 'c']
}
fn floats() -> &'static [f64; 2] {
    &[1.5, -2.25]
}
fn generic<T>() -> &'static [&'static str] {
    &["gen"]
}
fn clobber(n: u64) -> u64 {
    let x = [n; 32];
    x.iter().sum()
}

fn main() {
    let (ar, sl, fv, pa, ls, no, so, re) = (arr(), slice(), five(), pair(), lit_struct(), none(), some(), rep());
    let (st, sr, x, y, nm, ea, eb, ss) = (strs(), str_ref(), a(), b(), named(), ea(), eb(), some_str());
    let (by, ch, fl, g1, g2) = (bytes(), chars(), floats(), generic::<u8>(), generic::<u16>());
    println!("{}", clobber(5));
    println!("{:?} {:?} {} {:?} {:?} {:?} {:?} {:?}", ar, sl, fv, pa, ls, no, so, re);
    println!("{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}", st, sr, x, y, nm, ea, eb, ss);
    println!("{:?} {:?} {:?} {:?} {:?}", by, ch, fl, g1, g2);
}
