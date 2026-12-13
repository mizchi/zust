#[derive(Debug)]
struct Count<T = usize>(T);

#[derive(Debug, PartialEq)]
struct TooLarge<T>(T);

trait CountFrom<T>: Sized {
    fn from_count(input: T) -> Result<Self, TooLarge<T>>;
}

impl CountFrom<usize> for Count<usize> {
    fn from_count(input: usize) -> Result<Self, TooLarge<usize>> {
        Ok(Self(input))
    }
}

impl CountFrom<usize> for Count<u64> {
    fn from_count(input: usize) -> Result<Self, TooLarge<usize>> {
        Ok(Self(input as u64))
    }
}

impl CountFrom<u64> for Count<u64> {
    fn from_count(input: u64) -> Result<Self, TooLarge<u64>> {
        Ok(Self(input))
    }
}

impl Count<u64> {
    fn bytes(self) -> [u8; 8] {
        self.0.to_be_bytes()
    }
}

fn via_param(input: usize) -> Result<[u8; 8], TooLarge<usize>> {
    let count = Ok::<usize, TooLarge<usize>>(input).and_then(Count::from_count)?;
    Ok(count.bytes())
}

fn main() {
    assert_eq!(via_param(23), Ok([0, 0, 0, 0, 0, 0, 0, 23]));

    let small: fn(usize) -> Result<Count<usize>, TooLarge<usize>> = Count::from_count;
    let big: fn(usize) -> Result<Count<u64>, TooLarge<usize>> = Count::from_count;
    let wide: fn(u64) -> Result<Count<u64>, TooLarge<u64>> = Count::from_count;
    assert_eq!(small(11).unwrap().0, 11usize);
    assert_eq!(big(17).unwrap().0, 17u64);
    assert_eq!(wide(19).unwrap().0, 19u64);
}
