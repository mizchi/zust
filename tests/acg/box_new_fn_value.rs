struct Stream<'a>(&'a str);
trait Parse: Sized { fn parse(input: &Stream) -> Result<Self, String>; }
impl<'a> Stream<'a> { fn parse<T: Parse>(&self) -> Result<T, String> { T::parse(self) } }
struct Num(u32);
impl Parse for Num { fn parse(input: &Stream) -> Result<Self, String> { input.0.trim().parse().map(Num).map_err(|_| "bad".to_string()) } }
impl<T: Parse> Parse for Box<T> { fn parse(input: &Stream) -> Result<Self, String> { input.parse().map(Box::new) } }
fn main() { let s = Stream(" 9 "); let b: Box<Num> = s.parse().unwrap(); println!("{}", b.0); }
