// itertools' izip! over two `&mut` arrays and a row, with a row type only the trait's use gives (rav1e's variance).

mod it {
    pub use std::iter as __std_iter;
    #[macro_export]
    macro_rules! izip {
    ( @closure $p:pat => $tup:expr ) => { |$p| $tup };
    ( @closure $p:pat => ( $($tup:tt)* ) , $_iter:expr $( , $tail:expr )* ) => { $crate::izip!(@closure ($p, b) => ( $($tup)*, b ) $( , $tail )*) };
    ($first:expr $(,)*) => { $crate::it::__std_iter::IntoIterator::into_iter($first) };
    ($first:expr, $second:expr $(,)*) => { $crate::it::__std_iter::Iterator::zip($crate::it::__std_iter::IntoIterator::into_iter($first), $second,) };
    ( $first:expr $( , $rest:expr )* $(,)* ) => { { let iter = $crate::it::__std_iter::IntoIterator::into_iter($first); $( let iter = $crate::it::__std_iter::Iterator::zip(iter, $rest); )* $crate::it::__std_iter::Iterator::map(iter, $crate::izip!(@closure a => (a) $( , $rest )*)) } };
}
}
trait Cf<T> {
    fn cast_from(v: T) -> Self;
}
impl Cf<u8> for u16 {
    fn cast_from(v: u8) -> u16 {
        v as u16
    }
}
impl Cf<u16> for u16 {
    fn cast_from(v: u16) -> u16 {
        v
    }
}
trait Px: Copy
where
    u16: Cf<Self>,
{
}
impl Px for u8 {}
impl Px for u16 {}
struct Pr<'a, T> {
    d: &'a [T],
    s: usize,
}
impl<T> std::ops::Index<usize> for Pr<'_, T> {
    type Output = [T];
    fn index(&self, i: usize) -> &[T] {
        &self.d[i * self.s..][..self.s]
    }
}
fn var<T: Px>(src: &Pr<'_, T>) -> u32
where
    u16: Cf<T>,
{
    let mut a: [u16; 2] = [0; 2];
    let mut b: [u32; 2] = [0; 2];
    for j in 0..2 {
        let row = &src[j][0..2];
        for (sum_s, sum_s2, s) in izip!(&mut a, &mut b, row) {
            let s: u16 = u16::cast_from(*s);
            *sum_s += s;
            let s: u32 = s as u32;
            *sum_s2 += s * s;
        }
    }
    a.iter().map(|&x| x as u32).sum::<u32>() + b.iter().sum::<u32>()
}
fn main() {
    println!(
        "{} {}",
        var(&Pr {
            d: &[1u8, 2, 3, 4],
            s: 2
        },),
        var(&Pr {
            d: &[1u16, 2, 3, 4],
            s: 2
        })
    );
}
