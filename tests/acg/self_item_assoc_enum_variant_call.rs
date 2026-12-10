// `Self::Item::F1(7)`: a variant of the impl's associated type, an enum (ttf-parser's stat.rs)
#[derive(Debug)]
enum Sub<'a> { F1(u16), F2(&'a [u8]), E }
struct It<'a> { d: &'a [u8], i: usize }
impl<'a> Iterator for It<'a> {
    type Item = Sub<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        let v = *self.d.get(self.i)?;
        self.i += 1;
        let value = match v {
            1 => Self::Item::F1(7),
            2 => { let x = &self.d[..1]; Self::Item::F2(x) }
            _ => Self::Item::E,
        };
        Some(value)
    }
}
fn main() { let d = [1u8, 2, 3]; let v: Vec<_> = It { d: &d, i: 0 }.collect(); println!("{:?}", v); }
