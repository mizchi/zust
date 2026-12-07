fn read_array<const N: usize>(value: u8) -> Result<[u8; N], ()> {
    Ok([value; N])
}

fn parse(value: u8) -> Result<u8, ()> {
    let first = match read_array(value)? {
        [0] => 1,
        [x] => x,
    };
    let [] = read_array(0)?;
    let [left, right] = read_array(first)?;
    let [head, tail @ ..] = read_array::<2>(right)?;
    Ok(left + head + tail[0])
}

fn main() {
    assert_eq!(parse(0), Ok(3));
    println!("{:?}", parse(3));
}
