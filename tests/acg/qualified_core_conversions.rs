struct Input(u32);
struct Schema(u32);

impl TryFrom<Input> for Schema {
    type Error = ();
    fn try_from(value: Input) -> Result<Self, ()> {
        Ok(Self(value.0 + 1))
    }
}

fn main() {
    let schema = <Schema as ::core::convert::TryFrom<_>>::try_from(Input(41)).unwrap();
    println!("{} {}", schema.0, <u16 as ::core::convert::From<u8>>::from(12));
}
