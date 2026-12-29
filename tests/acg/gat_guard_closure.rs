use std::ops::Deref;

struct Guard<'a, T>(&'a T);
impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.0
    }
}
trait Store {
    type Ref<'a, T: 'a>: Deref<Target = T>;
}
struct Local;
impl Store for Local {
    type Ref<'a, T: 'a> = Guard<'a, T>;
}
trait Read: Sized {
    type Target: Clone + 'static;
    type Storage: Store;
    fn raw(&self) -> View<'_, Self>;
}
#[allow(type_alias_bounds)]
type View<'a, T: Read, O = <T as Read>::Target> = <T::Storage as Store>::Ref<'a, O>;
trait Ext: Read {
    fn read(&self) -> View<'_, Self> {
        self.raw()
    }
    fn value(&self) -> Self::Target {
        let get = move || Self::read(self).clone();
        get()
    }
}
impl<T: Read> Ext for T {}
struct S(String);
impl Read for S {
    type Target = String;
    type Storage = Local;
    fn raw(&self) -> Guard<'_, String> {
        Guard(&self.0)
    }
}
fn main() {
    println!("{}", S(String::from("hello")).value());
}
