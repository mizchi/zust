trait Map<I> { type Out; fn apply(&mut self, value: I) -> Self::Out; }
struct Accumulator(u32);
impl Map<u32> for Accumulator {
    type Out = u32;
    fn apply(&mut self, value: u32) -> u32 { self.0 += value; self.0 }
}
fn build(seed: u32) -> impl Map<u32, Out = u32> { Accumulator(seed) }
fn wrapped(seed: u32) -> impl FnMut(u32) -> u32 {
    let mut parser = build(seed);
    move |value| parser.apply(value)
}
fn make<T>(value: T) -> T { value }
fn select<T: Copy>(seed: T) -> impl FnMut(u32) -> T {
    let state = make(seed);
    move |_value| state
}
fn main() {
    let mut parser = wrapped(10);
    println!("{} {} {}", parser(2), parser(5), select(9u8)(3u32));
}
