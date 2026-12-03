// `Chars`, `CharIndices` and `Bytes` are `Clone` (strsim passes `a.chars()` to an `Iterator + Clone` parameter)
fn count2<I: Iterator<Item = char> + Clone>(it: I) -> usize { it.clone().count() + it.count() }
fn main() {
    let s = "héllo";
    let c = s.chars();
    let mut d = c.clone();
    d.next();
    println!("{} {} {}", c.count(), d.count(), count2(s.chars()));
    let ci = s.char_indices();
    let b = s.bytes();
    println!("{} {}", ci.clone().count(), b.clone().count());
}
