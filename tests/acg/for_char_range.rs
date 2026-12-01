// A range of chars in a `for`, its ends from calls (regex-syntax's `for ch in r.start()..=r.end()`): over the chars,
// the surrogates skipped, with `rev` and a label
struct R { lo: char, hi: char }
impl R {
    fn start(&self) -> char { self.lo }
    fn end(&self) -> char { self.hi }
}
fn main() {
    let r = R { lo: 'x', hi: 'z' };
    let mut s = String::new();
    for ch in r.start()..=r.end() {
        s.push(ch);
    }
    for c in 'a'..'d' {
        s.push(c);
    }
    let mut v = vec![];
    for c in '\u{D7FE}'..='\u{E001}' {
        v.push(c);
    }
    'outer: for a in 'a'..='c' {
        for b in ('a'..='c').rev() {
            if b == a {
                continue 'outer;
            }
            s.push(b);
        }
    }
    println!("{} {} {:?}", s, v.len(), ('p'..='r').rev().collect::<String>());
}
