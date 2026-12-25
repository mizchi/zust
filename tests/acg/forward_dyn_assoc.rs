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
    type Output = <T as Visit<'a>>::Output;
    fn simd(&mut self) -> Option<&mut dyn Simd<'a, Output = Self::Output>> {
        Visit::simd(&mut **self)
    }
}
impl<'a, T: Simd<'a> + ?Sized> Simd<'a> for &mut T {
    fn get(&mut self) -> Self::Output {
        T::get(&mut *self)
    }
}
struct Adapter<'b, T>(&'b mut T);
impl<'a, T: Visit<'a>> Visit<'a> for Adapter<'_, T> {
    type Output = <T as Visit<'a>>::Output;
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
type Status<T> = Result<T, u8>;
struct Validator<T>(T);
impl<'a, T> Visit<'a> for Validator<T> {
    type Output = Status<()>;
    fn simd(&mut self) -> Option<&mut dyn Simd<'a, Output = Self::Output>> {
        Some(self)
    }
}
impl<'a, T> Simd<'a> for Validator<T> {
    fn get(&mut self) -> Status<()> {
        Ok(())
    }
}
#[derive(Debug)]
struct Oper<'b>(&'b str);
struct Foo;
impl<'a> Visit<'a> for Foo {
    type Output = Oper<'a>;
    fn simd(&mut self) -> Option<&mut dyn Simd<'a, Output = Self::Output>> {
        Some(self)
    }
}
impl<'a> Simd<'a> for Foo {
    fn get(&mut self) -> Oper<'a> {
        Oper("43")
    }
}
fn main() {
    println!("{:?}", Reader("").read(&mut Adapter(&mut Foo)));
    println!("{:?}", Reader("").read(&mut Validator(3u8)));
}
