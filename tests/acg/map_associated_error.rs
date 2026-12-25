trait Input {
    type Error;
    fn get(self) -> u8;
}
struct Number<E>(u8, std::marker::PhantomData<E>);
impl<E> Input for Number<E> {
    type Error = E;
    fn get(self) -> u8 { self.0 }
}

trait Convert<E> {
    type Output: Input<Error = E>;
    fn convert(self) -> Self::Output;
}
impl<E> Convert<E> for u8 {
    type Output = Number<E>;
    fn convert(self) -> Number<E> { Number(self, std::marker::PhantomData) }
}

struct Seed;
impl Seed {
    fn decode<D: Input>(self, v: D) -> Result<u8, D::Error> { Ok(v.get()) }
}

fn run() -> Result<Option<u8>, String> {
    Seed.decode(7u8.convert()).map(Some)
}

fn main() {
    println!("{:?}", run());
}
