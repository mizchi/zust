// `len()` of ranges: `Range` / `RangeInclusive` of the integer types std gives it for, also one with no
// `Range<` written (uuid's `bounds.len()`), and a struct's own `start` field beside a `len()` of something else.
struct K { bounds: std::ops::Range<usize> }
fn f(bounds: std::ops::Range<usize>) -> usize { bounds.len() - 1 }
fn main() {
    plain();
    untyped();
    let r = 3usize..9;
    println!("{}", r.len() - 2);
    let r2 = 3u8..=9;
    println!("{}", r2.len());
    println!("{}", f(2..7));
    let k = K { bounds: 1..4 };
    println!("{}", k.bounds.len());
    println!("{}", (0..5u32).len());
}
struct Sp { start: usize, end: usize }
fn pick(s: &str) -> (std::ops::RangeInclusive<u8>, usize) { (2..=s.len() as u8, 1) }
fn untyped() {
    let v = vec![1u8, 2, 3];
    let (bounds, k) = match v.len() { 3 => (1..v.len() - 1, 7), _ => (0..v.len(), 8) };
    let sp = Sp { start: bounds.start, end: bounds.end };
    println!("{} {} {} {}", bounds.len(), k, sp.start, sp.end);
    let neg = -3i8..4;
    println!("{}", neg.len());
    let (inc, _) = pick("abcdef");
    println!("{} {}", inc.len(), (5u8..=4).len());
    let mut it = 250u8..=255;
    it.next(); it.next_back();
    println!("{}", it.len());
    let mut e = 9u16..=9; e.next();
    println!("{}", e.len());
}
struct Own { start: usize }
fn plain() { let v = vec![1u8, 2]; let sp = Own { start: 1 }; let mut s = sp.start; for i in 0..v.len() { s += i; } println!("{}", s); }
