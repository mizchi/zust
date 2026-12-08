struct Retry(u8);
impl FromIterator<u8> for Retry {
    fn from_iter<I: IntoIterator<Item = u8>>(items: I) -> Self {
        let mut items = items.into_iter();
        let first = items.next().unwrap_or(0);
        let second = items.next().unwrap_or(0);
        let third = items.next().unwrap_or(0);
        Retry(first + second + third)
    }
}
fn main() {
    let mut calls = 0;
    let failed: Result<Retry, u8> = [Ok(3u8), Err(7u8), Ok(9u8)].into_iter().map(|item| {
        calls += 1;
        item
    }).collect();
    println!("{} {calls}", failed.err().unwrap());
    let passed: Result<Retry, u8> = [Ok::<u8, u8>(3), Ok(9u8)].into_iter().collect();
    println!("{}", passed.unwrap().0);
}
