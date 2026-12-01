// `it.unzip()` of a mapped char_indices into `(Vec<_>, Vec<_>)`: the halves of its Item
// `graphemes.iter().map(|g| classify(g))` with `classify(s: &str)` and graphemes a `Vec<_>` from `unzip`: g is a
// `&&str`, coerced; the element stays `&str` (convert_case's split)
fn classify(s: &str) -> bool {
    s.chars().all(|c| c.is_uppercase())
}
fn starts_upper(s: &[&str]) -> bool {
    s.first().is_some_and(|g| classify(g))
}
fn main() {
    let s = "aBcD";
    let (indices, graphemes): (Vec<_>, Vec<_>) = s.char_indices().map(|(i, c)| (i, &s[i..i + c.len_utf8()])).unzip();
    let flags: Vec<bool> = graphemes.iter().map(|g| classify(g)).collect();
    let ups: Vec<bool> = (0..graphemes.len()).map(|i| starts_upper(&graphemes[i..])).collect();
    println!("{:?} {:?} {:?} {:?}", indices, graphemes, flags, ups);
}
