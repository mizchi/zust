// `let (indices, graphemes): (Vec<_>, Vec<_>) = it.unzip();` of an iterator of `(usize, &str)`: a `Vec<&str>`,
// whose slices are `&[&str]` (convert_case's split)
fn classify(s: &str) -> bool {
    s.chars().all(|c| c.is_uppercase())
}
fn starts_upper(s: &[&str]) -> bool {
    s.first().is_some_and(|g| g.chars().all(|c| c.is_uppercase()))
}
struct Idx<'a> {
    s: &'a str,
    i: usize,
}
impl<'a> Iterator for Idx<'a> {
    type Item = (usize, &'a str);
    fn next(&mut self) -> Option<(usize, &'a str)> {
        let c = self.s[self.i..].chars().next()?;
        let at = self.i;
        self.i += c.len_utf8();
        Some((at, &self.s[at..self.i]))
    }
}
fn main() {
    let s = "aBcD";
    let (indices, graphemes): (Vec<_>, Vec<_>) = Idx { s, i: 0 }.unzip();
    let n = indices.last().copied().unwrap_or(0) + graphemes.last().map(|g| g.len()).unwrap_or(0);
    let flags: Vec<bool> = graphemes.iter().map(|g| classify(g)).collect();
    println!("{:?}", flags);
    let ups: Vec<bool> = (0..graphemes.len()).map(|i| starts_upper(&graphemes[i..])).collect();
    println!("{:?} {:?} {} {:?}", indices, graphemes, n, ups);
}
