// an impl for a Box of the trait's own object beside a blanket impl for closures: no overlap, as a trait object
// of a trait with no supertrait is no closure (winnow's Parser)
trait Parser<I, O, E> {
    fn parse_next(&mut self, i: &mut I) -> Result<O, E>;
}
impl<I, O, E, F> Parser<I, O, E> for F
where
    F: FnMut(&mut I) -> Result<O, E>,
{
    fn parse_next(&mut self, i: &mut I) -> Result<O, E> {
        self(i)
    }
}
impl<I, O, E> Parser<I, O, E> for Box<dyn Parser<I, O, E> + '_> {
    fn parse_next(&mut self, i: &mut I) -> Result<O, E> {
        (**self).parse_next(i)
    }
}
impl<I, E> Parser<I, u8, E> for u8 {
    fn parse_next(&mut self, _i: &mut I) -> Result<u8, E> {
        Ok(*self)
    }
}
fn one(i: &mut u32) -> Result<u32, ()> {
    *i += 1;
    Ok(*i)
}
fn main() {
    let mut n = 1u32;
    let mut f = |i: &mut u32| one(i);
    println!("{:?}", f.parse_next(&mut n));
    let mut b: Box<dyn Parser<u32, u32, ()>> = Box::new(one);
    println!("{:?}", b.parse_next(&mut n));
    let mut c = |i: &mut u32| -> Result<u32, ()> { Ok(*i * 2) };
    println!("{:?}", c.parse_next(&mut n));
    let mut k = 7u8;
    let r: Result<u8, ()> = k.parse_next(&mut n);
    println!("{:?}", r);
}
