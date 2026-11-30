// `&C`, `&C.field` and `&ARR` of a const returned as `&'static` (#433): the const is promoted to static data, as rustc
// does, so the reference outlives the fn. clobber overwrites the stack in between, so a reference into a dead frame
// reads something else
struct S {
    a: u32,
    tags: [u8; 8],
}
struct Outer {
    s: S,
    n: u16,
}
const C: S = S { a: 7, tags: [0xff; 8] };
const ARR: [u8; 8] = [0xee; 8];
const O: Outer = Outer { s: S { a: 3, tags: [0x11; 8] }, n: 513 };
const INT: u64 = 0x0123_4567_89ab_cdef;
const GRID: [[u8; 3]; 2] = [[1, 2, 3], [4, 5, 6]];

fn whole() -> &'static S {
    &C
}
fn field() -> &'static [u8; 8] {
    &C.tags
}
fn arr() -> &'static [u8; 8] {
    &ARR
}
fn local_const() -> &'static [u8; 8] {
    const L: S = S { a: 1, tags: [0xdd; 8] };
    &L.tags
}
fn nested_field() -> &'static [u8; 8] {
    &O.s.tags
}
fn outer() -> &'static Outer {
    &O
}
fn int() -> &'static u64 {
    &INT
}
fn elem() -> &'static u8 {
    &ARR[3]
}
fn sub() -> &'static [u8] {
    &C.tags[2..]
}
fn cell() -> &'static u8 {
    &GRID[1][2]
}
fn clobber(n: u64) -> u64 {
    let x = [n; 16];
    x.iter().sum()
}

fn main() {
    let (w, f, a, l) = (whole(), field(), arr(), local_const());
    let (nf, o, i, e) = (nested_field(), outer(), int(), elem());
    let (s, g) = (sub(), cell());
    println!("{}", clobber(3));
    println!("{} {} {} {} {}", w.a, w.tags[0], f[0], a[0], l[0]);
    println!("{:?} {:?} {:?}", w.tags, f, l);
    println!("{} {} {} {:x} {}", nf[7], o.s.a, o.n, i, e);
    println!("{:?} {}", s, g);
}
