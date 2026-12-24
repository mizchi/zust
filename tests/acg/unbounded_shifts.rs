// unbounded_shl / unbounded_shr: 0 at a shift of the width or more (a negative signed one shifted right: -1)
fn main() {
    let m = (!0u32).unbounded_shr(32);
    let k = (!0u32).unbounded_shr(4);
    println!("{m:x} {k:x} {} {}", 1u8.unbounded_shl(7), 1u8.unbounded_shl(8));
    for n in [0u32, 1, 63, 64, 100] {
        println!("{} {} {} {}", (-8i64).unbounded_shr(n), 8i64.unbounded_shr(n), (-1i16).unbounded_shl(n), u128::MAX.unbounded_shr(n) == 0);
    }
    let x: usize = 1;
    println!("{}", x.unbounded_shl(usize::BITS) + x.unbounded_shl(3));
}
