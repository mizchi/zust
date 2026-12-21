use std::num::{NonZeroI128, NonZeroU128};
fn main() {
    let x = NonZeroU128::new(1u128 << 64).unwrap();
    println!(
        "{} {} {}",
        x.checked_pow(2).is_none(),
        x.saturating_pow(2).get() == u128::MAX,
        x.checked_pow(1) == Some(x)
    );
    let y = NonZeroI128::new(-(1i128 << 64)).unwrap();
    println!(
        "{} {} {}",
        y.checked_pow(3).is_none(),
        y.saturating_pow(3).get() == i128::MIN,
        y.saturating_pow(2).get() == i128::MAX
    );
}
