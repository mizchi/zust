fn main() {
    let values = [1u8, 2];
    let first = values.as_ptr();
    let second = unsafe { first.add(1) };
    println!("{} {} {}", first.eq(&first), first.eq(&second), (&first).ne(&second));

    let one = &values[..1] as *const [u8];
    let two = &values[..] as *const [u8];
    println!("{} {} {}", one.eq(&one), one.eq(&two), (&one).ne(&two));

    let mut numbers = [3u32, 4];
    let first = numbers.as_mut_ptr();
    let second = unsafe { first.add(1) };
    println!("{} {}", first.eq(&first), first.ne(&second));
}
