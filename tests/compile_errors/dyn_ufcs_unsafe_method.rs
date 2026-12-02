// A trait's `unsafe` method through `<T as Tr>::m` of an object T, outside an `unsafe` block: E0133
trait Danger { unsafe fn act(&self) -> u32; }
impl Danger for u32 { unsafe fn act(&self) -> u32 { *self } }
fn call<T: ?Sized + Danger>(x: &T) -> u32 { <T as Danger>::act(x) }
fn main() { let d: &dyn Danger = &3u32; println!("{}", call(d)); }
