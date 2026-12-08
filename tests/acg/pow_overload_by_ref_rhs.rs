// A method call among one trait's impls with other arguments for one Self, beside an inherent method of the name:
// the impl whose argument the call's is, `self.data.pow(rhs)` of an `rhs: &u8` (num-bigint's power.rs, issue 898)
trait Pow<Rhs> { type Output; fn pow(self, rhs: Rhs) -> Self::Output; }
struct Big(u64);
impl Big { fn pow(&self, rhs: u32) -> Big { Big(self.0 * 1000 + rhs as u64) } }
impl Pow<&Big> for Big { type Output = Big; fn pow(self, r: &Big) -> Big { Big(self.0 + 100) } }
impl Pow<Big> for Big { type Output = Big; fn pow(self, r: Big) -> Big { Big(self.0 + 200) } }
impl Pow<&Big> for &Big { type Output = Big; fn pow(self, r: &Big) -> Big { Big(self.0 + 300) } }
impl Pow<Big> for &Big { type Output = Big; fn pow(self, r: Big) -> Big { Big(self.0 + 400) } }
macro_rules! imp { ($T:ty) => {
    impl Pow<$T> for Big { type Output = Big; fn pow(self, r: $T) -> Big { Big(self.0 + 1) } }
    impl Pow<&$T> for Big { type Output = Big; fn pow(self, r: &$T) -> Big { Big(self.0 + 2) } }
    impl Pow<$T> for &Big { type Output = Big; fn pow(self, r: $T) -> Big { Big(self.0 + 3) } }
    impl Pow<&$T> for &Big { type Output = Big; fn pow(self, r: &$T) -> Big { Big(self.0 + 4) } }
} }
imp!(u8); imp!(u16); imp!(u32); imp!(u64);
struct V { data: Big }
macro_rules! vimp { ($T:ty) => {
    impl Pow<$T> for V { type Output = Big; fn pow(self, r: $T) -> Big { self.data.pow(r) } }
    impl Pow<&$T> for V { type Output = Big; fn pow(self, r: &$T) -> Big { self.data.pow(r) } }
} }
vimp!(u8); vimp!(u16); vimp!(Big);
fn main() { println!("{} {} {}", Pow::pow(V { data: Big(5) }, &1u8).0, V { data: Big(5) }.pow(1u16).0, V { data: Big(5) }.pow(&Big(1)).0); }
