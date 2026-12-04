fn main() {
    let a = br"123";
    let b = "123".as_bytes();
    let short = "12".as_bytes();
    assert_eq!(br"123", "123".as_bytes());
    assert_eq!(a, "123".as_bytes());
    assert_eq!(b, b"123");
    assert_ne!(a, short);
    assert_ne!(short, a);

    let mut array = [49u8, 50, 51];
    let equal = &mut array == b;
    println!("{equal} {}", b"123" != "12".as_bytes());
}
