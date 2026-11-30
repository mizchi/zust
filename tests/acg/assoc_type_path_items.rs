// #265: a path through an instance's associated type, `V::Half::BYTES` / `V::Half::splat(b)` (aho-corasick's teddy),
// `Self::Guard::new()` (parking_lot's raw_mutex), `T::Half::BYTES` in a generic impl
trait Vector { const BYTES: usize; fn splat(b: u8) -> Self; fn get(&self) -> u8; }
#[derive(Clone, Copy)]
struct V16(u8);
impl Vector for V16 { const BYTES: usize = 16; fn splat(b: u8) -> Self { V16(b) } fn get(&self) -> u8 { self.0 } }
trait Fat { type Half: Vector; }
struct V32;
impl Fat for V32 { type Half = V16; }
fn half<V: Fat>(b: u8) -> (usize, u8) { let h = V::Half::splat(b); (V::Half::BYTES * 2, h.get()) }
struct G(u8);
impl G { fn new() -> G { G(9) } }
trait Lock { type Guard; fn lock(&self) -> Self::Guard; }
struct L;
impl Lock for L { type Guard = G; fn lock(&self) -> Self::Guard { let g = Self::Guard::new(); g } }
struct W<T>(T);
impl<T: Fat> W<T> { fn bytes(&self) -> usize { T::Half::BYTES } }
fn main() { println!("{:?} {} {}", half::<V32>(3), L.lock().0, W(V32).bytes()); }
