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

fn main() {
    println!("{}", List.reducer(1u8));
}
