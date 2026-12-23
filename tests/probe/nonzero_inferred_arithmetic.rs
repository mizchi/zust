use std::num::NonZero;
fn main() {
    let a = NonZero::new(41u64).unwrap();
    let b = a.checked_add(1).unwrap();
    println!("{}", b);
    let c: NonZero<u64> = NonZero::new(41).unwrap();
    println!("{}", c);
    let d = std::num::NonZeroU8::new(3).unwrap();
    println!("{} {:?}", d.get(), d.checked_add(1));
}
