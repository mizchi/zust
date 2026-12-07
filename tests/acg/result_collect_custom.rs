struct Total(u8);

impl FromIterator<u8> for Total {
    fn from_iter<I: IntoIterator<Item = u8>>(iter: I) -> Self {
        let mut total = 0;
        for value in iter {
            total += value;
        }
        Total(total)
    }
}

fn main() {
    let total: Result<Total, u8> = [Ok::<u8, u8>(2), Ok(3)].into_iter().collect();
    let text: Result<String, u8> = [Ok::<char, u8>('a'), Ok('b')].into_iter().collect();
    let values = [Ok::<u8, u8>(4)].into_iter().collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(values[0], 4);
    let mut consumed = 0;
    let failure: Result<Total, u8> = [Ok::<u8, u8>(7), Err(9u8), Ok(2)]
        .into_iter()
        .map(|item| {
            consumed += 1;
            item
        })
        .collect();
    println!("{} {} {} {consumed}", total.unwrap().0, text.unwrap(), failure.err().unwrap());
}
