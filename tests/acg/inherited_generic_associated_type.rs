trait Consumer<T> {
    type Reducer;
}

trait Unindexed<T>: Consumer<T> {
    fn reducer(&self, _: T) -> Self::Reducer;
}

struct List;

impl<T> Consumer<T> for List {
    type Reducer = u32;
}

impl<T> Unindexed<T> for List {
    fn reducer(&self, _: T) -> Self::Reducer {
        5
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

fn main() {
    println!("{} {}", List.reducer(1u8), IndexedList.indexed(1u8));
}
