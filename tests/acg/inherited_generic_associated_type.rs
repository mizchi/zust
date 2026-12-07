trait Consumer<T> {
    type Reducer;
}

trait Unindexed<T>: Consumer<T> {
    fn reducer(&self, _: T) -> Self::Reducer;
}

struct List;

impl<T> Consumer<T> for List {
    type Reducer = T;
}

impl<T> Unindexed<T> for List {
    fn reducer(&self, value: T) -> Self::Reducer {
        value
    }
}

trait Indexed<T>: Sized + Consumer<Self> {
    fn indexed(&self, _: T) -> Self::Reducer;
}

struct IndexedList;

impl Consumer<IndexedList> for IndexedList {
    type Reducer = u64;
}

impl<T> Indexed<T> for IndexedList {
    fn indexed(&self, _: T) -> Self::Reducer {
        8
    }
}

#[allow(non_camel_case_types)]
struct __zust_super_arg_0;
trait Fixed<T>: Consumer<__zust_super_arg_0> {
    fn fixed(&self, _: T) -> Self::Reducer;
}
struct FixedList;
impl Consumer<__zust_super_arg_0> for FixedList { type Reducer = u32; }
impl Consumer<u8> for FixedList { type Reducer = u64; }
impl Fixed<u8> for FixedList {
    fn fixed(&self, _: u8) -> Self::Reducer { 11u32 }
}

fn main() {
    println!("{} {} {}", List.reducer(1u8), IndexedList.indexed(1u8), FixedList.fixed(1u8));
}
