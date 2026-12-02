struct Holder<T> { list: Vec<T> }

// Macro expansion places the local type, its uses and Drop on one line.
macro_rules! project {
    () => { const _: () = { struct Projection<'p, T> { list: &'p mut Vec<T> } impl<T> Holder<T> { fn project(&mut self) -> Projection<'_, T> { Projection { list: &mut self.list } } } impl<T> Drop for Holder<T> { fn drop(&mut self) { println!("drop {}", self.project().list.len()); } } }; };
}
project!();

struct Other(u8);
// The same local name in a second const denotes a different type, with the impls reversed.
const _: () = { struct Projection(u8); impl Drop for Other { fn drop(&mut self) { println!("other {}", self.project().0); } } impl Other { fn project(&self) -> Projection { Projection(self.0) } } };

mod other { pub const answer: u8 = 10; }
struct Tag;
struct VariantTag;
struct Shadow;
const _: () = { struct Data { x: u8 } impl Shadow { fn get() -> u8 { let Data = 7u8; let _: Option<Data> = None; let _: Vec<Option<Data>> = Vec::<Option<Data>>::new(); Data } } };
struct Namespaces;
const _: () = { struct N { x: u8 } const N: u8 = 3; impl Namespaces { fn get() -> u8 { let n: N = N { x: N }; n.x + N } } };
struct Destructure;
const _: () = { struct Data { value: u8 } struct Pair(u8); struct Flag; enum Kind { Value(u8) } impl Destructure { fn get() -> u8 { let Data { value } = Data { value: 7 }; let Pair(x) = Pair(2); let Flag = Flag; let Kind::Value(y) = Kind::Value(3); value + x + y } } };
const _: () = { const VALUE: u8 = 7; enum E { #[allow(non_camel_case_types)] VALUE, With(u8) } impl VariantTag { fn get() -> u8 { let _ = E::VALUE; match E::With(VALUE) { E::With(x) => x, E::VALUE => 0 } } } };
#[allow(non_upper_case_globals)]
const _: () = { const answer: u8 = 7; fn value() -> u8 { answer } struct Data { value: u8, answer: u8 } impl Tag { fn get() -> u8 { let d = Data { value: value(), answer }; d.value + d.answer + other::answer } } };

#[allow(non_upper_case_globals)]
const N__h0: u8 = 10;
struct Capture;
const _: () = { const N: u8 = 7; impl Capture { fn get() -> u8 { N + N__h0 } } };
struct Args;
const _: () = { const N: u8 = 7; fn value() -> u8 { N } struct Data { value: u8 } impl Args { fn get(Data { value: x }: Data) -> u8 { x + value() } fn run() -> u8 { Self::get(Data { value: 2 }) } } };
struct Bounds;
const _: () = { type Data = u8; impl Bounds { fn get<T>() -> Data where T: Copy, Data: Copy { 7 } } };
struct GenericNames;
const _: () = { struct N { x: u8 } impl GenericNames { fn get<const N: u8>() -> N { N { x: N } } } };
fn main() {
    println!("generic {}", GenericNames::get::<6>().x);
    println!("bound {}", Bounds::get::<u8>());
    println!("args {} {}", Args::run(), Capture::get());
    let mut h = Holder { list: vec![1u8, 2] };
    h.project().list.push(3);
    drop(h);
    drop(Other(4));
    println!("tag {} {}", Tag::get(), VariantTag::get());
    println!("pattern {} {}", Destructure::get(), Shadow::get());
    println!("namespaces {}", Namespaces::get());
    println!("end");
}
