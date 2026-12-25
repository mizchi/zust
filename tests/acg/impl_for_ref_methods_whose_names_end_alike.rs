// An impl for a reference (jni's `impl<T> Reference for &T`) whose methods' names end with another method's
// (`kind_from_raw`, `global_kind_from_raw`, `raw`): each is checked against its own declaration, not E0195
trait Reference: Sized {
    type Kind<'local>: Reference + 'local;
    type Global: Reference + 'static;
    fn raw(&self) -> usize;
    fn kind_from_raw<'env>(raw: usize) -> Self::Kind<'env>;
    fn global_kind_from_raw(raw: usize) -> Self::Global;
}
#[derive(Clone, Copy)]
struct Obj<'a>(usize, std::marker::PhantomData<&'a ()>);
impl Reference for Obj<'_> {
    type Kind<'env> = Obj<'env>;
    type Global = Obj<'static>;
    fn raw(&self) -> usize { self.0 }
    fn kind_from_raw<'env>(raw: usize) -> Obj<'env> { Obj(raw, std::marker::PhantomData) }
    fn global_kind_from_raw(raw: usize) -> Obj<'static> { Obj(raw + 100, std::marker::PhantomData) }
}
impl<T: Reference> Reference for &T {
    type Kind<'local> = T::Kind<'local>;
    type Global = T::Global;
    fn raw(&self) -> usize { (*self).raw() }
    fn kind_from_raw<'env>(raw: usize) -> Self::Kind<'env> { T::kind_from_raw(raw) }
    fn global_kind_from_raw(raw: usize) -> Self::Global { T::global_kind_from_raw(raw) }
}
fn main() {
    let o = Obj(1, std::marker::PhantomData);
    let k = <&Obj as Reference>::kind_from_raw(5);
    let g = <&Obj as Reference>::global_kind_from_raw(5);
    println!("{} {} {}", (&o).raw(), k.raw(), g.raw());
}
