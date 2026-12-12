use std::num::{NonZero, NonZeroU8, NonZeroU16, NonZeroUsize};

fn main() {
    let small = NonZeroU8::new(u8::MAX).unwrap();
    let wide = NonZeroU16::new(u16::MAX).unwrap();
    let inferred: NonZeroUsize = wide.into();
    println!("{} {} {}", NonZeroUsize::from(small).get(), NonZero::<usize>::from(wide).get(), inferred.get());
}
