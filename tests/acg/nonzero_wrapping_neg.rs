use std::num::{NonZeroI8, NonZeroI16, NonZeroI32, NonZeroI64, NonZeroI128, NonZeroIsize};

const MIN_NEGATED: NonZeroI8 = NonZeroI8::MIN.wrapping_neg();

fn main() {
    let small = NonZeroI8::new(7).unwrap().wrapping_neg();
    let medium = NonZeroI16::new(-9).unwrap().wrapping_neg();
    let large = NonZeroI32::MIN.wrapping_neg();
    let bigger = NonZeroI64::MIN.wrapping_neg();
    let biggest = NonZeroI128::MIN.wrapping_neg();
    let pointer_size = NonZeroIsize::new(-13).unwrap().wrapping_neg();

    println!("{} {} {} {}", small.get(), medium.get(), pointer_size.get(), MIN_NEGATED.get());
    println!("{} {} {}", large.get() == i32::MIN, bigger.get() == i64::MIN, biggest.get() == i128::MIN);
}
