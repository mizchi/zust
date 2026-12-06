trait SampleBorrow<T> {
    fn borrow(&self) -> &T;
}
trait SampleUniform {
    type Sampler: Sampler<X = Self>;
}

impl<T: SampleUniform> SampleBorrow<T> for T {
    fn borrow(&self) -> &T { self }
}
impl<T: SampleUniform> SampleBorrow<T> for &T {
    fn borrow(&self) -> &T { self }
}

trait Sampler {
    type X;
    fn lower<B>(bound: B) -> Result<Self, ()>
    where
        Self: Sized,
        B: SampleBorrow<Self::X> + Sized;
}

struct Sample<T>(T);
macro_rules! sampler {
    ($ty:ty) => {
        impl SampleUniform for $ty {
            type Sampler = Sample<$ty>;
        }

        impl Sampler for Sample<$ty> {
            type X = $ty;

            fn lower<B>(bound: B) -> Result<Self, ()>
            where B: SampleBorrow<Self::X> + Sized {
                let result = *bound.borrow();
                Ok(Self(result))
            }
        }
    };
}
sampler!(f64);
sampler!(u32);

fn main() {
    let value = 1.75f64;
    println!("{} {}", Sample::<f64>::lower(value).unwrap().0, Sample::<f64>::lower(&value).unwrap().0);
}
