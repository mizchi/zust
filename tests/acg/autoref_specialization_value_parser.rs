use std::marker::PhantomData;
pub trait ValueEnum: Sized + Clone { fn name(&self) -> &'static str; }
pub trait Factory { fn make() -> String; }
impl Factory for u8 { fn make() -> String { "u8 factory".into() } }
pub struct Infer<T>(PhantomData<T>);
impl<T> Infer<T> { pub fn new() -> Self { Infer(PhantomData) } }
pub mod imp {
    use super::*;
    pub trait ImplsFactory { fn value_parser(&self) -> String; }
    impl<P: Factory> ImplsFactory for &&&Infer<P> { fn value_parser(&self) -> String { P::make() } }
    pub trait ImplsValueEnum { fn value_parser(&self) -> String; }
    impl<E: ValueEnum + Clone + Send + Sync + 'static> ImplsValueEnum for &&Infer<E> { fn value_parser(&self) -> String { "enum".into() } }
    pub trait ImplsFromStr { fn value_parser(&self) -> String; }
    impl<P: std::str::FromStr> ImplsFromStr for Infer<P> { fn value_parser(&self) -> String { "fromstr".into() } }
}
#[derive(Clone, Copy, Debug)]
enum Format { Text, Json }
impl ValueEnum for Format { fn name(&self) -> &'static str { match self { Format::Text => "text", Format::Json => "json" } } }
fn main() {
    use imp::*;
    let a = { let m = Infer::<u8>::new(); (&&&m).value_parser() };
    let b = { let m = Infer::<Format>::new(); (&&&m).value_parser() };
    let c = { let m = Infer::<i64>::new(); (&&&m).value_parser() };
    println!("{a} {b} {c} {}", Format::Json.name());
    let _ = Format::Text;
}
