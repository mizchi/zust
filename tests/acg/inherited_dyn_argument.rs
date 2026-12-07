trait Consumer<T> { type Reducer; }
trait Tag<T> { fn value(&self, _: T) -> u32; }
struct Tagger;
impl<T> Tag<T> for Tagger { fn value(&self, _: T) -> u32 { 29 } }
trait WithDyn<T>: Consumer<Box<dyn Tag<T>>> {
    fn convert(&self, value: Box<dyn Tag<T>>, _: T) -> Self::Reducer;
}
struct DynList;
impl<A> Consumer<A> for DynList { type Reducer = A; }
impl<T> WithDyn<T> for DynList {
    fn convert(&self, value: Box<dyn Tag<T>>, _: T) -> Self::Reducer { value }
}
fn main() {
    let value: Box<dyn Tag<u8>> = Box::new(Tagger);
    let result = DynList.convert(value, 1u8);
    println!("{}", result.value(2u8));
}
