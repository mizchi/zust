// `NonZero<T>`'s arithmetic, as std has it: generational-box 0.7.10's `self.generation.checked_add(1).unwrap()` on a
// `NonZeroU64` (dioxus 0.7's signals, #2290)
use std::num::{NonZero, NonZeroI32, NonZeroU8, NonZeroU64, NonZeroUsize};
struct Entry { generation: NonZeroU64 }
impl Entry {
    fn increment_generation(&mut self) { self.generation = self.generation.checked_add(1).unwrap(); }
}
fn main() {
    let mut e = Entry { generation: NonZero::new(41u64).unwrap() };
    e.increment_generation();
    println!("{}", e.generation);
    let m = NonZeroU8::new(200).unwrap();
    println!("{:?} {} {:?} {}", m.checked_add(100), m.saturating_add(100), m.checked_mul(NonZeroU8::new(2).unwrap()), m.saturating_mul(m));
    let t = NonZeroUsize::new(3).unwrap();
    println!("{:?} {} {:?} {} {}", t.checked_pow(4), t.saturating_pow(200), t.checked_next_power_of_two(), t.is_power_of_two(), t.count_ones());
    println!("{}", NonZeroU64::new(1000).unwrap().ilog10());
    let n = NonZeroI32::new(-5).unwrap();
    println!("{} {:?} {} {} {} {} {}", n.abs(), n.checked_neg(), n.unsigned_abs(), n.is_negative(), n.is_positive(), n.saturating_mul(n), n.wrapping_neg());
    let lo = NonZeroI32::MIN;
    println!("{:?} {} {} {:?} {}", lo.checked_abs(), lo.saturating_abs(), lo.wrapping_abs(), lo.checked_neg(), lo.saturating_neg());
}
