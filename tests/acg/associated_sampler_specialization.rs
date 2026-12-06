trait Sample: Sized {
    type Sampler: Sampler<Item = Self>;
}

trait Sampler {
    type Item;
    fn next() -> Result<Self::Item, ()>;
}

struct Fixed<T>(T);

impl Sampler for Fixed<i8> {
    type Item = i8;
    fn next() -> Result<i8, ()> {
        Ok(-2)
    }
}

impl Sampler for Fixed<u32> {
    type Item = u32;
    fn next() -> Result<u32, ()> {
        Ok(70_000)
    }
}

impl Sample for i8 {
    type Sampler = Fixed<i8>;
}

impl Sample for u32 {
    type Sampler = Fixed<u32>;
}

fn read<T: Sample>() -> T {
    T::Sampler::next().unwrap()
}

fn main() {
    println!("{} {}", read::<i8>(), read::<u32>());
}
