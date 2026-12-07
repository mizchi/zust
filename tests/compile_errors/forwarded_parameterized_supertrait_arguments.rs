trait Marker<T> {}
trait Base: Marker<u8> {}

struct Primary;
struct Secondary;

trait Certify<R> {}
impl<T: Base> Certify<Primary> for T {}
impl<T: Marker<u8>> Certify<Secondary> for T {}

trait Change<R> {}
impl<T, R> Change<(R,)> for T where T: Certify<R> {}

struct Wrap<T>(T);
impl<T> Wrap<T> {
    fn size<R>(self) -> usize where T: Change<R> {
        core::mem::size_of::<R>()
    }
}

fn ambiguous<T: Base>(value: Wrap<T>) -> usize {
    value.size::<(_,)>()
}

struct Value;
impl Marker<u8> for Value {}
impl Base for Value {}

fn main() {
    println!("{}", ambiguous(Wrap(Value)));
}
