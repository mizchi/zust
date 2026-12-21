use std::num::NonZeroU128 as N;
fn main() {
    let three = N::new(3u128).unwrap();
    let two = N::new(2u128).unwrap();
    println!(
        "{} {}",
        three.div_ceil(two).get(),
        N::new(u128::MAX).unwrap().div_ceil(two).get() == (1u128 << 127)
    );
}
