trait Stream {}
struct Source(i32);
struct Input;
impl Stream for Input {}
struct Reader(i32);

impl TryFrom<i32> for Reader {
    type Error = ();
    fn try_from(n: i32) -> Result<Self, ()> { Ok(Reader(n * 10)) }
}

impl Reader {
    fn try_from(value: Source) -> Result<Self, ()> { Ok(Reader(value.0 + 1)) }
    fn open(value: Source) -> Self { Self::try_from(value).unwrap() }
}

impl<T: Stream> From<T> for Reader {
    fn from(_: T) -> Self { Reader(77) }
}

fn main() {
    println!("{}", Reader::open(Source(1)).0);
    println!("{}", Reader::try_from(Source(2)).unwrap().0);
    println!("{}", <Reader>::try_from(Source(3)).unwrap().0);
    println!("{}", <Reader as TryFrom<i32>>::try_from(5).unwrap().0);
    println!("{}", <Reader as TryFrom<Input>>::try_from(Input).unwrap().0);
    let result: Result<Reader, std::convert::Infallible> = TryFrom::try_from(Input);
    println!("{}", result.unwrap().0);
    let via_trait: Reader = TryFrom::try_from(Input).unwrap();
    println!("{}", via_trait.0);
}
