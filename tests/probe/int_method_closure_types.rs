// An integer method's result type, where only the call says it: the element type of a collected closure
fn main() {
    let r = (0i32..6).map(|i| i.wrapping_mul(7).wrapping_rem(4)).collect::<Vec<_>>();
    let d = (0i32..6).map(|i| i.wrapping_div(4)).collect::<Vec<_>>();
    println!("{:?} {:?} {}", r, d, r[1] + d[5]);
    let od = (0i32..3).map(|i| (i - 7).overflowing_div(2)).collect::<Vec<_>>();
    let or = (0i32..3).map(|i| (i - 7).overflowing_rem(2)).collect::<Vec<_>>();
    println!("{:?} {:?}", od, or);
    let sl = (30u32..34).map(|i| 1u8.overflowing_shl(i)).collect::<Vec<_>>();
    let sr = (0i64..3).map(|i| (i - 9).overflowing_shr(65)).collect::<Vec<_>>();
    println!("{:?} {:?}", sl, sr);
    let ad = (0i32..3).map(|i| (i - 1).abs_diff(i32::MAX)).collect::<Vec<_>>();
    println!("{:?} {}", ad, ad[0] == 1u32 << 31);
}
