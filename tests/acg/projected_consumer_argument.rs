trait Consumer<T>: Sized {
    type Folder: Folder<T, Result = Self::Result>;
    type Result;
    fn into_folder(self) -> Self::Folder;
}
trait Child<I>: Consumer<I> {}
trait Folder<T> {
    type Result;
    fn complete(self) -> Self::Result;
}
trait Parallel {
    type Item;
}
struct Name;
impl Parallel for Name {
    type Item = u16;
}
struct Sink;
struct End;
impl<T> Consumer<T> for Sink {
    type Folder = End;
    type Result = usize;
    fn into_folder(self) -> End {
        End
    }
}
impl<T> Child<T> for Sink {}
impl<T> Folder<T> for End {
    type Result = usize;
    fn complete(self) -> usize {
        std::mem::size_of::<T>()
    }
}

struct Outer<C>(C);
struct Temp<C, R>(C, Option<R>);
struct List;
impl Parallel for List {
    type Item = Name;
}
impl<T: Parallel, C: Child<T::Item>> Consumer<T> for Outer<C> {
    type Folder = Temp<C, C::Result>;
    type Result = C::Result;
    fn into_folder(self) -> Self::Folder {
        Temp(self.0, None)
    }
}
impl<T: Parallel, C: Child<T::Item>> Child<T> for Outer<C> {}
impl<T: Parallel, C: Child<T::Item>> Folder<T> for Temp<C, C::Result> {
    type Result = C::Result;
    fn complete(self) -> Self::Result {
        self.0.into_folder().complete()
    }
}
fn run<U: Parallel, C>(x: C) -> C::Result
where
    C: Child<U::Item>,
{
    x.into_folder().complete()
}
fn main() {
    println!("{}", run::<Name, _>(Sink));
    println!("{}", run::<List, _>(Outer(Sink)));
}
