fn main() {
    let all = &mut ..;
    println!("{}", std::mem::size_of_val(all));
    let mut lo = 4;
    let mut hi = 8;
    let bounded = &mut lo..&mut hi;
    *bounded.start += 1;
    println!("{} {}", lo, hi);
}
