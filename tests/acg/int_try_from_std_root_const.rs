// `usize::try_from(core::isize::MAX)` (regex-automata): the argument through std's root is the integer
use std::time::Duration;

#[derive(Debug)]
struct Micros(u64);

impl TryFrom<Duration> for Micros {
    type Error = <u64 as TryFrom<u128>>::Error;

    fn try_from(duration: Duration) -> Result<Self, Self::Error> {
        Ok(Self(duration.as_micros().try_into()?))
    }
}

fn main() {
    let max = usize::try_from(core::isize::MAX).unwrap();
    let m2 = u32::try_from(core::u64::MAX).is_err();
    let m3 = usize::try_from(isize::MAX).unwrap();
    println!("{} {} {}", max, m2, m3);
    let count = Micros::try_from(Duration::from_micros(29)).unwrap().0;
    let overflow: Result<u64, <u128 as TryInto<u64>>::Error> = u128::MAX.try_into();
    println!("{count} {} {}", overflow.is_err(), Micros::try_from(Duration::from_secs(u64::MAX)).is_err());
}
