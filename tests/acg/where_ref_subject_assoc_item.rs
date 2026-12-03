// A type parameter that only a where clause on a reference to another parameter names, as its associated type
// (`where &'a I: IntoIterator<Item = E>`): E is the subject's `Item` once I is known (strsim's `generic_jaro`)
use std::str::Chars;
struct StringWrapper<'a>(&'a str);
impl<'a, 'b> IntoIterator for &'a StringWrapper<'b> {
    type Item = char;
    type IntoIter = Chars<'b>;
    fn into_iter(self) -> Self::IntoIter { self.0.chars() }
}
fn common<'a, 'b, Iter1, Iter2, Elem1, Elem2>(a: &'a Iter1, b: &'b Iter2) -> usize
where
    &'a Iter1: IntoIterator<Item = Elem1>,
    &'b Iter2: IntoIterator<Item = Elem2>,
    Elem1: PartialEq<Elem2>,
{
    let mut n = 0;
    for x in a.into_iter() {
        for y in b.into_iter() {
            if x == y { n += 1; }
        }
    }
    n
}
fn main() {
    println!("{}", common(&StringWrapper("hello"), &StringWrapper("world")));
    let v = vec![1u8, 2, 3];
    let w = [2u8, 3, 4];
    println!("{}", common(&v, &w));
}
