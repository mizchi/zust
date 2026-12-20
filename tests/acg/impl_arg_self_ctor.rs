// der 0.8.3 (features std, zeroize) src/document.rs:303, in `impl SecretDocument`:
// `pub fn read_der_file(path: impl AsRef<Path>) -> Result<Self, Error> { Document::read_der_file(path).map(Self) }`
struct Doc(u32);

impl Doc {
    fn with_arg<T: Into<u32>>(n: T, _s: impl AsRef<str>) -> Self {
        let f = Self;
        f(n.into())
    }
    fn parse(s: impl AsRef<str>) -> Option<Self> {
        s.as_ref().parse::<u32>().ok().map(Self)
    }
}

fn main() {
    let d = Doc::parse("7").unwrap();
    println!("{}", d.0);

    println!("{}", Doc::with_arg(8u32, "x").0);
}
