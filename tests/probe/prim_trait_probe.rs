// A program's trait method named like a builtin of numbers / char / str / slices (#360, from zust-fuzz diff): rustc's
// probe takes the type's own method only where the type has one and the try's receiver is the one it takes; else the
// trait's impl at the step whose Self it makes (char has no `leading_zeros`, u8 no `abs`, i32 no `is_ascii`, u32 no
// `signum`), and the number's own method first where it has one (`n.count_ones()` beside a blanket impl)
trait Lz { fn leading_zeros(self) -> u32; }
impl Lz for char { fn leading_zeros(self) -> u32 { 2 } }
trait Ab { fn abs(&self) -> u32; }
impl Ab for u8 { fn abs(&self) -> u32 { 3 } }
trait Asc { fn is_ascii(&self) -> u32; }
impl<T> Asc for T { fn is_ascii(&self) -> u32 { 1 } }
trait Co { fn count_ones(&self) -> u32; }
impl<T> Co for T { fn count_ones(&self) -> u32 { 1 } }
trait Sg { fn signum(self) -> u32; }
impl<T> Sg for &T { fn signum(self) -> u32 { 9 } }
trait Fl { fn floor(&self) -> u32; }
impl Fl for f64 { fn floor(&self) -> u32 { 4 } }
trait Fi { fn first(&self) -> u32; }
impl Fi for [i32; 3] { fn first(&self) -> u32 { 1 } }
impl<T: Fi> Fi for &T { fn first(&self) -> u32 { 2 } }
// (a call that names its trait is that trait's, whatever the type's own; an impl for arrays whose bound fails is no
// array's: the slice's own `first`)
trait Cn { fn count_zeros(self) -> u32; }
impl<T> Cn for T { fn count_zeros(self) -> u32 { 99 } }
trait Marker {}
trait Fm { fn last(&self) -> u32; }
impl<T: Marker> Fm for [T; 2] { fn last(&self) -> u32 { 7 } }
impl<T: Fm> Fm for &T { fn last(&self) -> u32 { (**self).last() + 1 } }
struct Mk;
impl Marker for Mk {}
// (a blanket impl that keeps the trait's default is the type's at the try that takes it; a call naming its trait
// reborrows a `&mut U` for `&self`: Self is U)
trait Df { fn swap_bytes(&self) -> u32 { 99 } }
impl<T> Df for T {}
trait Sz { fn leading_ones(&self) -> usize; }
impl<T> Sz for T { fn leading_ones(&self) -> usize { std::mem::size_of::<Self>() } }
// (a value of a type parameter takes its bound's method, whichever other trait the type it stands for implements)
trait Va { fn value(&self) -> u32; }
trait Vb { fn value(self) -> &'static str; }
impl Va for u32 { fn value(&self) -> u32 { 1 } }
impl Vb for u32 { fn value(self) -> &'static str { "b" } }
trait Ac { fn abs(&self) -> &'static str; }
impl Ac for i32 { fn abs(&self) -> &'static str { "c" } }
fn by_bound<T: Va>(x: T) -> u32 { x.value() + 1 }
fn by_bound_ref<T: Va>(x: &T) -> u32 { x.value() }
fn by_bound_abs<T: Ac>(x: T) -> &'static str { x.abs() }
// (a blanket impl whose bound is a trait implemented for references holds of `&X` only where that impl's bounds
// hold of X: no Marker for u32, so `(&&5u32).count_ones()` is the number's)
trait Rm {}
trait Rf { fn rf(&self) {} }
impl<T: Rm> Rf for &T {}
trait Rc { fn trailing_ones(&self) -> u32 { 99 } }
impl<T: Rf> Rc for T {}
// (the number's own method's type where the probe takes it, `f.floor()` an f64 beside a trait's `floor`; `from_be` is
// an associated fn, no receiver's; a range index in parentheses is the same place)
trait Fb { fn from_be(self) -> u8; }
impl Fb for u8 { fn from_be(self) -> u8 { 77 } }
trait Sa { fn abs(&self) -> usize; }
impl Sa for [u8] { fn abs(&self) -> usize { self.len() } }
// (a name the compiler has no builtin of, `cast_signed` / `checked_add_unsigned`: a blanket impl's method of it is the
// call's, whatever integer it is)
trait Cast { fn cast_signed(self) -> u8; fn checked_add_unsigned(self, x: u8) -> u8; }
impl<T> Cast for T { fn cast_signed(self) -> u8 { 99 } fn checked_add_unsigned(self, _x: u8) -> u8 { 98 } }
fn main() {
    let c = 'a';
    println!("{:?} {:?}", (&&c).leading_zeros(), c.leading_zeros());
    let b = 65u8;
    println!("{:?}", (&b).abs());
    let mut i = -3i32;
    println!("{:?} {:?}", (&&mut i).is_ascii(), b.is_ascii());
    let n = 5u32;
    println!("{:?} {:?}", n.count_ones(), (&&n).count_ones());
    let mut m = 5u32;
    println!("{:?}", (&mut m).signum());
    let f = 4.5f64;
    println!("{:?} {:?}", (&f).floor(), f.floor());
    let ar = [1, 2, 3];
    println!("{:?} {:?}", (&&ar).first(), ar.first());
    println!("{:?} {:?} {:?}", Cn::count_zeros(5u32), 5u32.count_zeros(), <u8 as Cn>::count_zeros(1));
    println!("{:?} {:?}", (&&[1i32, 2]).last(), (&&[Mk, Mk]).last());
    println!("{:?} {:?}", (&5u32).swap_bytes(), 5u32.swap_bytes());
    let r = &mut 5u8;
    println!("{:?} {:?}", Sz::leading_ones(r), Sz::leading_ones(&5u8));
    println!("{:?} {:?} {:?} {:?}", by_bound(5u32), by_bound_ref(&5u32), by_bound_abs(-2i32), Vb::value(5u32));
    println!("{:?}", (&&5u32).trailing_ones());
    let g = 4.5f64;
    let y = g.floor();
    println!("{:?} {:?}", y * 2.0, 5u8.from_be());
    let sa = [1u8, 2, 3];
    println!("{:?} {:?}", (sa[1..]).abs(), sa[1..].abs());
    println!("{:?} {:?}", 5i8.cast_signed(), 5u8.checked_add_unsigned(1));
}
