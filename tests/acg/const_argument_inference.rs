trait Tag<T> {}
impl<T> Tag<T> for [u8; 7] {}
struct Buffer<const LEN: usize>;
impl<const LEN: usize> Buffer<LEN>
where
    [u8; LEN]: Tag<[(); LEN]>,
{
    fn len() -> usize {
        LEN
    }
}

trait Inspect {
    fn length(&self) -> usize;
}
impl Inspect for [i32; 4] {
    fn length(&self) -> usize { self.len() }
}
impl Inspect for [i64; 8] {
    fn length(&self) -> usize { self.len() }
}
fn array<T, const LEN: usize>() -> [T; LEN]
where
    [T; LEN]: Default,
{
    Default::default()
}

trait Token<const N: usize> {}
struct Unit;
impl<const N: usize> Token<N> for Unit {}
fn token<const N: usize>() -> impl Token<N> { Unit }
fn consume<const SIZE: usize>(_: impl Token<SIZE>) -> usize { SIZE }
async fn make<const N: usize>() -> impl Token<N> { Unit }
async fn check_output() {
    assert_eq!(consume(make::<4>().await), 4);
}

fn main() {
    let short = array();
    let _: [_; 4] = short;
    let a = Inspect::length(&short);
    let long = array();
    let b = Inspect::length(&long);
    let _: [_; 8] = long;
    println!("{} {} {} {}", Buffer::len(), a, b, consume(token::<9>()));
    let _ = check_output;
}
