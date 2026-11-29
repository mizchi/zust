// `x.checked_add_signed(d)` of the unsigned integers: None below 0 or past MAX (matchit's, #262)
fn main() {
    let xs: [usize; 4] = [0, 5, usize::MAX - 1, usize::MAX];
    let ds: [isize; 5] = [0, 1, -1, -6, isize::MIN];
    for &x in &xs {
        for &d in &ds {
            println!("{} {} {:?}", x, d, x.checked_add_signed(d));
        }
    }
    println!("{:?} {:?} {:?}", 200u8.checked_add_signed(60), 200u8.checked_add_signed(-128), 3u8.checked_add_signed(-4));
    println!("{:?} {:?}", 7u32.checked_add_signed(-7), u64::MAX.checked_add_signed(i64::MIN));
    println!("{:?} {:?}", 1u16.checked_add_signed(i16::MAX), u128::MAX.checked_add_signed(1));
}
