// #320: a float constant through std's root, `::core::f32::NAN` / `std::f32::consts::PI`, types an unsuffixed float
// literal beside it for a generic's parameter (num-traits' `clamp(0., ::core::f32::NAN, 1.)`); a `&f32`'s clamp is the
// float's own (nu-ansi-term's `rhs.clamp(0.0, 1.0)`), a `&u8`'s Ord's
fn clamp<T: PartialOrd + Copy>(input: T, min: T, max: T) -> T {
    if input < min { min } else if input > max { max } else { input }
}

fn id<T: Copy>(a: T, b: T) -> T {
    if true { a } else { b }
}

fn mul(l: u8, rhs: &f32) -> u8 {
    (l as f32 * rhs.clamp(0.0, 1.0)) as u8
}

fn main() {
    println!("{}", clamp(0., ::core::f32::NAN, 1.).is_nan());
    println!("{}", clamp(2.5, 0., 1.));
    println!("{} {} {}", id(0., std::f32::consts::PI), id(0., core::f64::consts::E), id(1., std::f32::consts::LN_2));
    println!("{} {} {}", mul(200, &0.5), mul(200, &2.0), mul(200, &-1.0));
    let v = [5u8, 9];
    let r = &v[0];
    println!("{}", r.clamp(&1, &4));
}
