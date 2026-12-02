// `usize::try_from(core::isize::MAX)` (regex-automata): the argument through std's root is the integer
fn main() {
    let max = usize::try_from(core::isize::MAX).unwrap();
    let m2 = u32::try_from(core::u64::MAX).is_err();
    let m3 = usize::try_from(isize::MAX).unwrap();
    println!("{} {} {}", max, m2, m3);
}
