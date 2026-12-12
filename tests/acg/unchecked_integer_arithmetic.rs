const STEP: i8 = unsafe { 3i8.unchecked_add(5) };
const WIDE: u128 = unsafe { u128::unchecked_mul(u128::MAX / 3, 3) };
fn main() {
    let value = &4i8;
    let sub = unsafe { value.unchecked_sub(9) };
    let wide = unsafe { core::primitive::u128::unchecked_add(WIDE - 2, 2) };
    let mul = unsafe { i64::unchecked_mul(-11, 4) };
    assert_eq!((STEP, sub, wide, mul), (8, -5, u128::MAX, -44));
    println!("{STEP} {sub} {wide} {mul}");
}
