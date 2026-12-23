use std::marker::PhantomData;

trait Identity { type Output: ?Sized; }
impl<T: ?Sized> Identity for T { type Output = T; }
trait Value: 'static { fn value(&self) -> u32; }
impl Value for u32 { fn value(&self) -> u32 { *self } }
impl Value for <dyn Value as Identity>::Output where Self: 'static {
    fn value(&self) -> u32 { panic!("projected impl used instead of the object's vtable") }
}
fn read<T: Value + ?Sized>(x: &T) -> u32 { x.value() }

trait Factory { type Product; }
struct Maker;
impl Factory for Maker { type Product = u16; }
trait Measure { fn size(&self) -> usize; }
impl<F, R, P> Measure for (F, PhantomData<R>)
where F: Fn() -> R, Maker: Factory<Product = P>, P: Sized {
    fn size(&self) -> usize { std::mem::size_of::<P>() }
}
fn make() -> impl Sized {}

fn main() {
    println!("{}", read(&42u32 as &dyn Value));
    let obj = &(make, PhantomData) as &dyn Measure;
    println!("{}", obj.size());
}
