// impls for const arguments past u32 (typenum's `impl ToUInt for Const<4294967296> { type Output = .. }` on 64-bit
// targets) do not conflict with the one for 0
struct Const<const N: usize>;
trait ToU { type Output; }
impl ToU for Const<0> { type Output = u8; }
impl ToU for Const<1> { type Output = u16; }
#[cfg(target_pointer_width = "64")]
impl ToU for Const<4294967296> { type Output = u32; }
#[cfg(target_pointer_width = "64")]
impl ToU for Const<8589934592> { type Output = u64; }
fn main() {
    let x: <Const<1> as ToU>::Output = 700;
    let y: <Const<0> as ToU>::Output = 7;
    println!("{} {}", x, y);
}
