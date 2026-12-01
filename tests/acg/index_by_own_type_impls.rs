// The program's Index impls by its own index types for slices, a Vec, a boxed slice and str (regex-automata's
// PatternID / StateID / Span), and methods on what an impl whose Output is a slice or a str gives
#[derive(Clone, Copy, Debug)]
struct Pid(u32);
impl Pid {
    fn as_usize(self) -> usize {
        self.0 as usize
    }
}
impl<T> core::ops::Index<Pid> for [T] {
    type Output = T;
    fn index(&self, i: Pid) -> &T {
        &self[i.as_usize()]
    }
}
impl<T> core::ops::IndexMut<Pid> for [T] {
    fn index_mut(&mut self, i: Pid) -> &mut T {
        &mut self[i.as_usize()]
    }
}
impl<T> core::ops::Index<Pid> for Vec<T> {
    type Output = T;
    fn index(&self, i: Pid) -> &T {
        &self[i.as_usize()]
    }
}
#[derive(Clone, Copy)]
struct Span {
    start: usize,
    end: usize,
}
impl core::ops::Index<Span> for [u8] {
    type Output = [u8];
    fn index(&self, s: Span) -> &[u8] {
        &self[s.start..s.end]
    }
}
impl core::ops::IndexMut<Span> for [u8] {
    fn index_mut(&mut self, s: Span) -> &mut [u8] {
        &mut self[s.start..s.end]
    }
}
impl core::ops::Index<Span> for str {
    type Output = str;
    fn index(&self, s: Span) -> &str {
        &self[s.start..s.end]
    }
}
struct Set {
    which: Box<[bool]>,
}
impl Set {
    fn contains(&self, p: Pid) -> bool {
        p.as_usize() < self.which.len() && self.which[p]
    }
    fn insert(&mut self, p: Pid) {
        self.which[p] = true;
    }
}
fn find(haystack: &[u8], span: Span, b: u8) -> Option<usize> {
    haystack[span].iter().position(|&x| x == b).map(|i| span.start + i)
}
#[derive(Clone, Copy)]
struct Alternate;
impl core::ops::Index<Alternate> for [u32] {
    type Output = u32;
    fn index(&self, _: Alternate) -> &u32 { &self[0] }
}
impl core::ops::IndexMut<Alternate> for [u32] {
    fn index_mut(&mut self, _: Alternate) -> &mut u32 { &mut self[1] }
}
impl core::ops::Index<Alternate> for [u8] {
    type Output = [u8];
    fn index(&self, _: Alternate) -> &[u8] { &self[..1] }
}
fn main() {
    let mut words = [3u32, 4];
    words[Alternate] = 9;
    let via_slice: &[u32] = &words;
    let bytes: &[u8] = b"ab";
    println!("{} {} {}", via_slice[Alternate] + 1, words[1], bytes[Alternate].len());
    let mut s = Set { which: vec![false, true, false].into_boxed_slice() };
    s.insert(Pid(2));
    println!("{} {} {}", s.contains(Pid(0)), s.contains(Pid(1)), s.contains(Pid(2)));
    let v = vec![10, 20, 30];
    let mut a = [1, 2, 3];
    a[Pid(1)] += 5;
    println!("{} {}", v[Pid(2)], a[Pid(1)]);
    let h: &[u8] = b"hello";
    let sp = Span { start: 1, end: 4 };
    println!("{:?} {:?} {:?} {}", find(h, sp, b'l'), &h[sp], h[sp].to_vec(), h[sp].starts_with(b"el"));
    let mut buf = *b"abcdef";
    buf[sp].reverse();
    buf[Span { start: 0, end: 2 }].copy_from_slice(b"XY");
    println!("{}", String::from_utf8_lossy(&buf));
    let t = "regex";
    println!("{} {} {}", &t[sp], t[sp].len(), t[sp].to_uppercase());
}
