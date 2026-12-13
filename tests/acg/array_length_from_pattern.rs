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

fn repeated<T: From<[u8; N]>, const N: usize>() -> T {
    T::from([7; N])
}

struct Packet([u8; 3]);

impl From<[u8; 3]> for Packet {
    fn from(data: [u8; 3]) -> Self { Self(data) }
}

impl From<[u16; 2]> for Packet {
    fn from(_: [u16; 2]) -> Self { Self([0; 3]) }
}

fn as_array() -> [u8; 8] { repeated() }
fn as_packet() -> Packet { repeated() }

fn main() {
    assert_eq!(parse(0), Ok(3));
    println!("{:?}", parse(3));
    assert_eq!(as_array(), [7; 8]);
    assert_eq!(as_packet().0, [7; 3]);
}
