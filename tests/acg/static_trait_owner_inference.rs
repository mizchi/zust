#[derive(Debug)]
struct Count<T = usize>(T);

trait FromBytes<N>: Sized {
    fn from_bytes(n: N) -> Result<Self, ()>;
}

impl FromBytes<usize> for Count<usize> {
    fn from_bytes(n: usize) -> Result<Self, ()> {
        Ok(Count(n))
    }
}

impl FromBytes<u64> for Count<u64> {
    fn from_bytes(n: u64) -> Result<Self, ()> {
        Ok(Count(n))
    }
}

impl FromBytes<usize> for Count<u64> {
    fn from_bytes(n: usize) -> Result<Self, ()> {
        Ok(Count(n as u64))
    }
}

struct Lengths {
    first: Count<u64>,
    second: Count<u64>,
}

fn lengths(n: usize) -> Result<Lengths, ()> {
    let first = Count::from_bytes(n).map_err(|e| e)?;
    let second = Count::from_bytes(n + 1).map_err(|e| e)?;
    let out = Lengths { first, second };
    Ok(out)
}

fn main() {
    let lengths = lengths(10).unwrap();
    assert_eq!(lengths.first.0, 10);
    assert_eq!(lengths.second.0, 11);
    let fixed: Count<u64> = Count::from_bytes(12usize).unwrap();
    assert_eq!(fixed.0, 12);
    let result: Result<Count<u64>, ()> = Count::from_bytes(15usize);
    assert_eq!(result.unwrap().0, 15);
    let by_input = Count::from_bytes(13u64).unwrap();
    assert_eq!(by_input.0, 13u64);
    let written = Count::<usize>::from_bytes(14usize).unwrap();
    assert_eq!(written.0, 14usize);
}
