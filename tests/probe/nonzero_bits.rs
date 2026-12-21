use std::num::{NonZeroI8, NonZeroU16};
fn main() {
    let a = NonZeroU16::new(24).unwrap();
    println!(
        "{} {} {} {} {}",
        a.count_ones(),
        a.highest_one(),
        a.lowest_one(),
        a.bit_width(),
        a.cast_signed()
    );
    let b = NonZeroI8::new(-6).unwrap();
    println!(
        "{} {} {}",
        b.isolate_highest_one(),
        b.isolate_lowest_one(),
        b.cast_unsigned()
    );
}
