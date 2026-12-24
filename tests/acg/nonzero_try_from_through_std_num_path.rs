// A standard NonZero alias called through its std::num / core::num path is the alias: its argument's
// impl (`TryFrom<u64> for NonZero<u64>`), not another NonZero's (`TryFrom<NonZero<u128>>`). zip's
// `core::num::NonZeroU64::try_from(u64::from(x))`.
fn chunk(len: u32) -> Option<core::num::NonZeroU64> {
    core::num::NonZeroU64::try_from(u64::from(len)).ok()
}

fn main() {
    let x: u32 = 6;
    println!("{:?} {:?}", chunk(x), chunk(0));
    println!("{:?}", std::num::NonZeroU32::try_from(x).map(|n| n.get() * 2));
    let wide: u128 = 1 << 70;
    println!("{:?}", core::num::NonZeroU128::try_from(wide).is_ok());
    let small: Result<std::num::NonZeroU8, _> = std::num::NonZeroU8::try_from(std::num::NonZeroU16::new(300).unwrap());
    println!("{} {:?}", small.is_err(), ::core::num::NonZeroU16::try_from(300u16));
}
