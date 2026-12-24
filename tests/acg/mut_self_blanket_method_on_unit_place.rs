// A `&mut self` method of a blanket impl on a `()` place: of the place itself (block-buffer's
// `self.pos.zeroize()` with an associated `type Pos = ()`)
pub trait Zero { fn zero(&mut self); }
pub trait DefaultIsZero: Default + Copy {}
impl<Z: DefaultIsZero> Zero for Z { fn zero(&mut self) { *self = Z::default(); } }
impl DefaultIsZero for () {}
impl DefaultIsZero for u8 {}
pub trait Kind { type Pos: Default + Zero + core::fmt::Debug; }
pub struct Eager;
pub struct Lazy;
impl Kind for Eager { type Pos = (); }
impl Kind for Lazy { type Pos = u8; }
pub struct Buf<K: Kind> { pos: K::Pos, data: [u8; 4] }
impl<K: Kind> Buf<K> {
    fn reset(&mut self) {
        self.data.iter_mut().for_each(|b| *b = 0);
        self.pos.zero();
    }
}
fn main() {
    let mut e = Buf::<Eager> { pos: (), data: [1; 4] };
    let mut l = Buf::<Lazy> { pos: 3, data: [2; 4] };
    e.reset();
    l.reset();
    let mut u = ();
    u.zero();
    println!("{:?} {:?} {:?} {:?} {:?}", e.pos, e.data, l.pos, l.data, u);
}
