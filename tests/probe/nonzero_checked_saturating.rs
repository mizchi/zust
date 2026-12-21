use std::num::{NonZero, NonZeroI8, NonZeroU8};
fn main() {
    let n = NonZeroU8::new(16).unwrap();
    println!(
        "{:?} {} {:?} {}",
        n.checked_add(240),
        n.saturating_add(240),
        n.checked_mul(n),
        n.saturating_mul(n)
    );
    println!(
        "{:?} {} {:?} {}",
        n.checked_pow(1),
        n.saturating_pow(3),
        n.checked_next_power_of_two(),
        n.is_power_of_two()
    );
    let a = NonZeroI8::new(-3).unwrap();
    println!(
        "{:?} {} {:?} {}",
        a.checked_mul(a),
        a.saturating_mul(a),
        a.checked_pow(3),
        a.saturating_pow(7)
    );
    let min = NonZeroI8::MIN;
    println!(
        "{:?} {} {:?} {}",
        min.checked_abs(),
        min.saturating_abs(),
        min.checked_neg(),
        min.saturating_neg()
    );
    println!(
        "{:?} {} {:?} {}",
        min.overflowing_abs(),
        a.abs(),
        min.overflowing_neg(),
        a.unsigned_abs()
    );
    println!("{} {} {}", n.div_ceil(n), n.isqrt(), n.ilog10());
    let c: NonZero<char> = NonZero::new('q').unwrap();
    println!("{}", c.get());
}
