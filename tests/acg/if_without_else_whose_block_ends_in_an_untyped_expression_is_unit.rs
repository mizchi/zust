// The value of an `if` without `else` is (): a block ending in an expression nothing types, arrayvec's
// `[/*largest supported capacity is u32::MAX*/][CAP]` of an unreachable capacity check, is not an empty array to infer
type LenUint = u32;
struct Vec2<T, const CAP: usize> { xs: [Option<T>; CAP], len: LenUint }
impl<T: Copy, const CAP: usize> Vec2<T, CAP> {
    pub const fn new_const() -> Vec2<T, CAP> {
        if std::mem::size_of::<usize>() > std::mem::size_of::<LenUint>() {
            if CAP > LenUint::MAX as usize {
                [/*largest supported capacity is u32::MAX*/][CAP]
            }
        }
        Vec2 { xs: [None; CAP], len: 0 }
    }
}
fn main() {
    let v: Vec2<u8, 4> = Vec2::new_const();
    println!("{} {}", v.xs.len(), v.len);
    let mut n = 0;
    if v.len == 0 {
        n += 1
    }
    println!("{n}");
}
