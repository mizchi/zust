trait Parse: Sized {
    fn parse(input: u8) -> Self;
}

impl Parse for u16 {
    fn parse(input: u8) -> Self {
        input.into()
    }
}

struct Input(u8);

impl Input {
    fn parse<T: Parse>(&self) -> Result<T, ()> {
        Ok(T::parse(self.0))
    }
}

enum Parsed {
    Path(u16),
}

impl Parsed {
    fn read(input: &Input) -> Result<Self, ()> {
        input.parse().map(Self::Path)
    }
}

fn main() {
    let Parsed::Path(value) = Parsed::read(&Input(7)).unwrap();
    println!("{value}");
}
