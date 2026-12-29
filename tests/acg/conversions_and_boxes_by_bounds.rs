// Whose bounds hold tells the impl: a conversion a bound gives into a box of an object, beside the program's own `From`
// for that box; `A: Show` asked by `<A as ToOwned>::Owned: Show`, of a `Cow`; and of the impls of a trait for `Box<T>`
// and for `Box<[T]>`, the one this box is for.
use std::borrow::{Cow, ToOwned};

trait Show {
    fn show(&self) -> u8 {
        1
    }
}
struct S(u8);
impl Show for S {
    fn show(&self) -> u8 {
        self.0
    }
}
impl Show for String {}
impl Show for u8 {}
impl<T: Show + 'static> From<T> for Box<dyn Show> {
    fn from(value: T) -> Self {
        Box::new(value)
    }
}

struct Keep {
    one: Box<dyn Show>,
    other: Option<Box<dyn Show>>,
}
impl Keep {
    fn new(value: impl Into<Box<dyn Show>>) -> Self {
        Keep { one: value.into(), other: None }
    }
    fn with<R: Into<Box<dyn Show>>>(mut self, value: R) -> Self {
        let value: Box<dyn Show> = value.into();
        self.other = Some(value);
        self
    }
    fn by_from<R>(mut self, value: R) -> Self
    where
        Box<dyn Show>: From<R>,
    {
        self.one = From::from(value);
        self
    }
}

fn show<X: Show>(x: X) -> u8 {
    x.show()
}
fn owned<A: ToOwned + ?Sized>(value: Cow<A>) -> u8
where
    A::Owned: Show,
{
    show(value.into_owned())
}
struct Held<'a, A: ToOwned + ?Sized>(Cow<'a, A>);
impl<'a, A: ToOwned + ?Sized> Show for Held<'a, A>
where
    <A as ToOwned>::Owned: Show,
{
    fn show(&self) -> u8 {
        show(self.0.clone().into_owned()) + 10
    }
}

trait Val {
    fn val(&self) -> u8;
}
impl Val for u8 {
    fn val(&self) -> u8 {
        *self
    }
}
trait List: Val {
    fn size(&self) -> usize;
}
impl<T: ?Sized + Val> Val for Box<T> {
    fn val(&self) -> u8 {
        T::val(&**self)
    }
}
impl<T: ?Sized + List> List for Box<T> {
    fn size(&self) -> usize {
        T::size(&**self) + 100
    }
}
impl<T: Val> Val for Box<[T]> {
    fn val(&self) -> u8 {
        size_of(self as &dyn List) as u8
    }
}
impl<T: Val> List for Box<[T]> {
    fn size(&self) -> usize {
        self.len()
    }
}
struct Two;
impl Val for Two {
    fn val(&self) -> u8 {
        2
    }
}
impl List for Two {
    fn size(&self) -> usize {
        2
    }
}
fn size_of(list: &dyn List) -> usize {
    list.size()
}
fn all<T: Val>(list: Box<[T]>) -> [usize; 4] {
    [size_of(&list), list.size(), List::size(&list), <Box<[T]> as List>::size(&list)]
}

fn main() {
    let keep = Keep::new(S(4)).with(S(5));
    println!("{} {}", keep.one.show(), keep.other.unwrap().show());
    let keep = Keep::new(Box::new(S(6)) as Box<dyn Show>).with(7u8).by_from(S(8));
    println!("{} {}", keep.one.show(), keep.other.map_or(0, |other| other.show()));
    println!("{} {}", owned::<str>(Cow::Borrowed("a")), Held::<u8>(Cow::Owned(3)).show());
    let list: Box<[u8]> = vec![1, 2, 3].into_boxed_slice();
    println!("{} {}", list.val(), Box::new(Two).size());
    println!("{:?}", all(list));
}
