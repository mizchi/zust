const SAFE: () = if false {
    u64::from_str_radix("10", 37);
};

fn main() {
    let _ = SAFE;
    assert_eq!(i32::from_str_radix("-1234", 10), Ok(-1234));
    assert_eq!(u64::from_str_radix("10", 2), Ok(2));
    assert_eq!(u64::from_str_radix("Z", 36), Ok(35));
}
