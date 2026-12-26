// An impl's GAT whose where clause the trait's declaration gives (`type Kind<'l>: .. + 'l;`): another implementor's
// `Kind<'env>` outlives 'env whatever it is, so the impl asks nothing more than the trait (jni's JObjectArray)
trait Reference: Sized {
    /// The kind of the reference for a lifetime
    type Kind<'local>: Reference + Default + 'local;
    fn raw(&self) -> usize;
}

#[derive(Default)]
struct Obj<'a>(Option<&'a u8>);

impl<'a> Reference for Obj<'a> {
    type Kind<'local> = Obj<'local>;
    fn raw(&self) -> usize {
        self.0.map_or(0, |v| *v as usize)
    }
}

#[derive(Default)]
struct Array<'a, E: Reference + 'a> {
    items: Vec<E>,
    _p: std::marker::PhantomData<&'a ()>,
}

impl<'a, E: Reference + 'a> Reference for Array<'a, E> {
    type Kind<'env>
        = Array<'env, E::Kind<'env>>
    where
        <E as Reference>::Kind<'env>: 'env;
    fn raw(&self) -> usize {
        self.items.iter().map(|e| e.raw()).sum()
    }
}

fn main() {
    let (x, y) = (3u8, 4u8);
    let a = Array { items: vec![Obj(Some(&x)), Obj(Some(&y)), Obj(None)], _p: std::marker::PhantomData };
    let k: <Array<'_, Obj<'_>> as Reference>::Kind<'_> = Default::default();
    println!("{} {}", a.raw(), k.raw());
}
