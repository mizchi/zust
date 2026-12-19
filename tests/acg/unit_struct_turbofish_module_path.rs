// A unit struct with its type arguments, named through a module's re-export
// (serde's derives: `__Visitor { marker: _serde::__private::PhantomData::<Point>, lifetime: _serde::__private::PhantomData }`).
mod private {
    pub use std::marker::PhantomData;
    #[derive(Debug, Default, PartialEq)]
    pub struct Unit;
    #[derive(Debug, Default, PartialEq)]
    pub struct Tag<T>(pub std::marker::PhantomData<T>);
}
struct V<'de, T> {
    marker: private::PhantomData<T>,
    lifetime: std::marker::PhantomData<&'de ()>,
    n: u8,
}
fn size<T>(_: &private::PhantomData<T>) -> usize {
    std::mem::size_of::<T>()
}
trait Marker {
    fn marker(self) -> usize;
}

impl<T> Marker for &private::PhantomData<T> {
    fn marker(self) -> usize {
        std::mem::size_of::<T>()
    }
}

fn main() {
    assert_eq!((&std::marker::PhantomData::<u32>).marker(), 4);
    assert_eq!((&private::PhantomData::<u64>).marker(), 8);
    let v = V { marker: private::PhantomData::<u32>, lifetime: private::PhantomData, n: 3 };
    let w: V<String> = V { marker: std::marker::PhantomData::<String>, lifetime: core::marker::PhantomData::<&()>, n: 4 };
    let u = private::Unit;
    println!("{} {} {:?}", v.n, w.n, u);
    println!("{} {} {}", size(&v.marker), size(&w.marker) == std::mem::size_of::<String>(), std::mem::size_of_val(&v));
    println!("{}", size(&private::PhantomData::<[u8; 3]>));
    let _ = (v.lifetime, w.lifetime);
}
