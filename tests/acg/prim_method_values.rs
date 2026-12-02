// A number's or a char's built-in method of no other parameter, named as a value (chrono's `read_while(u8::is_ascii_digit)`)
fn rd<F: Fn(&u8) -> bool>(b: &[u8], f: F) -> usize { b.iter().take_while(|x| f(x)).count() }
fn main() {
    let v = vec![1u32, 4, 7];
    println!("{:?}", v.iter().copied().map(u32::count_ones).collect::<Vec<_>>());
    println!("{:?}", v.iter().copied().map(u32::is_power_of_two).collect::<Vec<_>>());
    println!("{:?}", [-1i32, 3].iter().copied().map(i32::abs).collect::<Vec<_>>());
    println!("{:?}", [2.0f64, 9.0].iter().copied().map(f64::sqrt).collect::<Vec<_>>());
    println!("{}", rd(b"12a", u8::is_ascii_digit));
    println!("{}", rd(b"ab1", u8::is_ascii_alphabetic));
    println!("{}", b"a1b2".iter().copied().take_while(u8::is_ascii_alphabetic).count());
    println!("{:?}", "a1".chars().filter(char::is_ascii_digit).count());
}
