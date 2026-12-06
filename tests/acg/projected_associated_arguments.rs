trait Lanes<T> {
    fn from_lanes(values: T) -> Self;
}
trait Restore<T> {
    fn restore(value: u8) -> T;
}
trait Machine {
    type Narrow;
    type Wide: Lanes<[Self::Narrow; 2]>;
    fn unpack<T>(&self, value: u8) -> T
    where
        Self: Restore<T>,
    {
        Self::restore(value)
    }
}
struct Wide<T>([T; 2]);
impl<T> Lanes<[T; 2]> for Wide<T> {
    fn from_lanes(values: [T; 2]) -> Self {
        Self(values)
    }
}
struct Small;
impl Machine for Small {
    type Narrow = u8;
    type Wide = Wide<u8>;
}
impl Restore<u8> for Small {
    fn restore(value: u8) -> u8 {
        value
    }
}
impl Restore<u32> for Small {
    fn restore(value: u8) -> u32 {
        u32::from(value) + 100
    }
}
struct Large;
impl Machine for Large {
    type Narrow = u32;
    type Wide = Wide<u32>;
}
impl Restore<u32> for Large {
    fn restore(value: u8) -> u32 {
        u32::from(value) + 100
    }
}
impl Restore<u8> for Large {
    fn restore(value: u8) -> u8 {
        value
    }
}
fn unpack_pair<M: Machine + Restore<M::Narrow>>(machine: M, input: [u8; 2]) -> M::Wide {
    let first = machine.unpack(input[0]);
    let second = machine.unpack(input[1]);
    M::Wide::from_lanes([first, second])
}
fn main() {
    let small = unpack_pair(Small, [3, 5]);
    let large = unpack_pair(Large, [7, 9]);
    println!(
        "{} {} {} {}",
        small.0[0], small.0[1], large.0[0], large.0[1]
    );
}
