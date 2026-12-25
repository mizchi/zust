trait Visit<'a> {
    type Output;
    fn simd(&mut self) -> Option<&mut dyn Simd<'a, Output = Self::Output>> {
        None
    }
}
trait Simd<'a>: Visit<'a> {
    fn get(&mut self) -> Self::Output;
}
impl<'a, T: Visit<'a> + ?Sized> Visit<'a> for &mut T {
    type Output = T::Output;
    fn simd(&mut self) -> Option<&mut dyn Simd<'a, Output = Self::Output>> {
        Visit::simd(&mut **self)
    }
}
impl<'a, T: Simd<'a> + ?Sized> Simd<'a> for &mut T {
    fn get(&mut self) -> Self::Output {
        (**self).get()
    }
}
struct Adapter<'b, T>(&'b mut T);
impl<'a, T: Visit<'a>> Visit<'a> for Adapter<'_, T> {
    type Output = T::Output;
    fn simd(&mut self) -> Option<&mut dyn Simd<'a, Output = Self::Output>> {
        self.0.simd()
    }
}
struct Reader<'a>(&'a str);
impl<'a> Reader<'a> {
    fn read<T: Visit<'a>>(&self, visitor: &mut T) -> Result<<T as Visit<'a>>::Output, ()> {
        if let Some(mut v) = visitor.simd() {
            return self.sub(&mut v);
        }
        Err(())
    }
    fn sub<T: Simd<'a>>(&self, visitor: &mut T) -> Result<<T as Visit<'a>>::Output, ()> {
        Ok(visitor.get())
    }
}
struct Foo;
impl<'a> Visit<'a> for Foo {
    type Output = u32;
    fn simd(&mut self) -> Option<&mut dyn Simd<'a, Output = Self::Output>> {
        Some(self)
    }
}
impl<'a> Simd<'a> for Foo {
    fn get(&mut self) -> u32 {
        43
    }
}
fn main() {
    println!("{:?}", Reader("").read(&mut Adapter(&mut Foo)));
}
