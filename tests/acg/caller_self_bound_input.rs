trait Consumer<T>: Sized {
    type Folder: Folder<T, Result = Self::Result>;
    type Result;
    fn into_folder(self) -> Self::Folder;
}
trait Folder<T> {
    type Result;
    fn complete(self) -> Self::Result;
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
impl<T> Folder<T> for End {
    type Result = usize;
    fn complete(self) -> usize {
        std::mem::size_of::<T>()
    }
}

trait Par: Sized {
    type Item;
    fn work<C: Consumer<Self::Item>>(self, c: C) -> C::Result;
}
trait Index: Par {
    fn drive<C>(self, c: C) -> C::Result
    where
        C: Consumer<Self::Item>;
}
struct Input<T>(T);
impl<T> Par for Input<T> {
    type Item = (T, T);
    fn work<C: Consumer<Self::Item>>(self, c: C) -> C::Result {
        let folder = c.into_folder();
        folder.complete()
    }
}
impl<T> Index for Input<T> {
    fn drive<C>(self, c: C) -> C::Result
    where
        C: Consumer<Self::Item>,
    {
        let folder = c.into_folder();
        folder.complete()
    }
}
fn main() {
    println!("{} {}", Input(1u32).work(Sink), Input(1u16).drive(Sink))
}
