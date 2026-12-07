trait EmptyStore<K, V> {
    const EMPTY: Self;
}

impl<K, V> EmptyStore<K, V> for Vec<(K, V)> {
    const EMPTY: Vec<(K, V)> = Vec::new();
}

struct Map<K, V, S = Vec<(K, V)>> {
    values: S,
    marker: std::marker::PhantomData<(K, V)>,
}

impl<K, V, S: EmptyStore<K, V>> Map<K, V, S> {
    fn new() -> Self {
        Self { values: S::EMPTY, marker: std::marker::PhantomData }
    }
}

struct Promotable<T>(T);

impl<T> Promotable<T> {
    const EMPTY: Option<Box<T>> = None;
}

fn promoted() -> &'static Option<Box<()>> {
    &Promotable::EMPTY
}

trait Tag {
    const KEY: u16;
}

impl Tag for () {
    const KEY: u16 = 12;
}

impl Tag for bool {
    const KEY: u16 = 25;
}

impl<F, T> Tag for F
where
    F: FnOnce() -> T,
    T: Tag,
{
    const KEY: u16 = T::KEY;
}

fn opaque_tag() -> impl Tag { () }
fn boolean_tag() -> bool { false }
fn tag_of<T: Tag>(_: T) -> u16 { T::KEY }

trait Measure<Source> {
    const WIDTH: usize;
}

impl<Source> Measure<Source> for () {
    const WIDTH: usize = core::mem::size_of::<Source>();
}

struct Wrap<T>(T);

// A struct default also enables checking the trait's const expression.
struct Marker<T = ()>(T);
trait SignedDefault<const N: i32 = { 0 - 1 }> {}

impl<T> Measure<(T, u8)> for Wrap<T> {
    const WIDTH: usize = core::mem::size_of::<T>();
}

trait DefaultMeasure<TKey, TValue = TKey> {
    const DEFAULT_WIDTH: usize;
}

impl<T> DefaultMeasure<T, T> for Wrap<T> {
    const DEFAULT_WIDTH: usize = core::mem::size_of::<T>();
}

impl<T> DefaultMeasure<u8, T> for () {
    const DEFAULT_WIDTH: usize = core::mem::size_of::<T>();
}

struct End;
struct Step<T>(T);

trait Depth<Source> {
    const VALUE: usize;
}

impl Depth<End> for () {
    const VALUE: usize = 0;
}

impl<T> Depth<Step<T>> for () where (): Depth<T> {
    const VALUE: usize = <() as Depth<T>>::VALUE + 1;
}

fn main() {
    assert!(promoted().is_none());
    assert_eq!(tag_of(opaque_tag), 12);
    assert_eq!(tag_of(boolean_tag as fn() -> bool), 25);
    let direct = Vec::<(u16, u64)>::EMPTY;
    let inferred: Vec<(u8, u32)> = Vec::EMPTY;
    let map = Map::<u16, u64>::new();
    println!("{} {} {}", direct.len(), inferred.len(), map.values.len());
    println!("{} {}", <() as Measure<u16>>::WIDTH, <() as Measure<[u8; 5]>>::WIDTH);
    println!("{} {}", <Wrap<u16> as Measure<_>>::WIDTH, <Wrap<u32> as Measure<(_, u8)>>::WIDTH);
    println!("{} {}", <Wrap<u16> as DefaultMeasure<u16>>::DEFAULT_WIDTH, <() as DefaultMeasure<u8>>::DEFAULT_WIDTH);
    println!("{}", <() as Depth<Step<Step<End>>>>::VALUE);
}
