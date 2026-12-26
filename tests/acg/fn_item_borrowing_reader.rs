struct Reader<'a>(&'a str);
struct Decl<'a>(&'a str);
enum Kind<'a> {
    Nested(Box<[Decl<'a>]>),
    Other,
}
fn read_nested<'a, T>(
    r: &mut Reader<'a>,
    d: u32,
    limit: usize,
    name: &str,
    read: fn(&mut Reader<'a>, u32) -> Result<T, ()>,
) -> Result<Box<[T]>, ()> {
    let mut v = Vec::new();
    for _ in 0..limit {
        v.push(read(r, d + 1)?);
    }
    Ok(v.into())
}
impl<'a> Decl<'a> {
    fn read(r: &mut Reader<'a>, d: u32) -> Result<Self, ()> {
        Ok(Decl(r.0))
    }
}
impl<'a> Kind<'a> {
    fn read(r: &mut Reader<'a>, d: u32) -> Result<Self, ()> {
        Ok(match d {
            0 => Kind::Nested(read_nested(r, d, 1, "items", Decl::read)?),
            _ => Kind::Other,
        })
    }
}
fn main() {
    if let Ok(Kind::Nested(v)) = Kind::read(&mut Reader("works"), 0) {
        println!("{}", v[0].0);
    }
}
