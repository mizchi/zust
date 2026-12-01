// `S { a, ..input.parse()? }`: the base is the struct's type, which picks `parse::<T>`'s T (syn's generics.rs)
trait Parse: Sized {
    fn parse(s: &Stream) -> Result<Self, String>;
}
struct Stream {
    v: u8,
}
impl Stream {
    fn parse<T: Parse>(&self) -> Result<T, String> {
        T::parse(self)
    }
}
#[derive(Debug)]
struct TypeParam {
    attrs: Vec<u8>,
    ident: u8,
    colon: bool,
}
impl Parse for TypeParam {
    fn parse(s: &Stream) -> Result<Self, String> {
        Ok(TypeParam { attrs: vec![], ident: s.v, colon: true })
    }
}
fn generic(input: &Stream) -> Result<TypeParam, String> {
    let attrs = vec![1u8, 2];
    Ok(TypeParam {
        attrs,
        ..input.parse()?
    })
}
fn main() {
    println!("{:?}", generic(&Stream { v: 9 }));
}
