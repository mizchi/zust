struct Values<T>(T);

impl<'a, T> IntoIterator for &'a Values<T> {
    type Item = &'a T;
    type IntoIter = std::iter::Once<&'a T>;

    fn into_iter(self) -> Self::IntoIter {
        std::iter::once(&self.0)
    }
}

trait Parser {
    type Output;
    fn parse(self) -> Result<Self::Output, ()>;
}

impl<T, F: FnOnce() -> Result<T, ()>> Parser for F {
    type Output = T;

    fn parse(self) -> Result<T, ()> {
        self()
    }
}

struct Input;

impl Input {
    fn run_parser<F: Parser>(&self, f: F) -> Result<F::Output, ()> {
        f.parse()
    }
}

impl<T> Values<T> {
    fn parse() -> Result<Values<u8>, ()> {
        Ok(Values(23))
    }
}

fn read() -> Result<i32, ()> {
    let mut total = 0;
    for value in &Input.run_parser(Values::<u8>::parse)? {
        total += i32::from(*value);
    }
    Ok(total)
}

fn main() {
    println!("{}", read().unwrap());
}
