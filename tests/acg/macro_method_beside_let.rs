// A method declared in a macro's body beside a `let` of the same name (simd-adler32's `array_impl!`): the method keeps
// its name, as items are not hygienic, and the local is the body's own
pub trait H {
    fn hash(&self) -> u32;
}
struct Acc(u32);
impl Acc {
    fn write(&mut self, b: &[u8]) { for x in b { self.0 = self.0 * 31 + *x as u32; } }
}
macro_rules! array_impl {
    ($($size:expr),+) => { $(array_impl!{@one $size})* };
    (@one $size:expr) => {
        impl H for [u8; $size] {
            fn hash(&self) -> u32 {
                let mut hash = Acc(1);
                hash.write(self);
                hash.0
            }
        }
    };
}
array_impl!(1, 2, 3);
fn main() {
    let hash = 7;
    println!("{} {} {}", [1u8].hash(), [1u8, 2].hash(), [1u8, 2, 3].hash() + hash);
}
