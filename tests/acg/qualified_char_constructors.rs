fn format_radix(mut x: u32, radix: u32) -> String {
    debug_assert!((2..=36).contains(&radix));
    let mut result = vec![];
    loop {
        let m = x % radix;
        x /= radix;
        result.push(std::char::from_digit(m, radix).unwrap());
        if x == 0 {
            break;
        }
    }
    result.into_iter().rev().collect()
}
fn main() {
    println!("{}", format_radix(255, 16));
    let mut chars = Vec::new();
    chars.push(core::char::from_digit(3, 10).unwrap());
    chars.push(std::char::from_u32(0x41).unwrap());
    chars.push(core::char::from_u32(0x42).unwrap());
    chars.push(unsafe { std::char::from_u32_unchecked(0x43) });
    println!("{}", chars.into_iter().collect::<String>());
}
