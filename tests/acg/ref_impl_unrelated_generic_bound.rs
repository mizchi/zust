// An unrelated impl Parser<T> cannot supply Emit on the borrowed
// element of a tuple returned by a blanket extension method.
trait Emit {
    fn emit(&self) -> u32;
}
#[derive(Clone)]
struct Item;
impl<T: Emit + ToOwned + ?Sized> Emit for std::borrow::Cow<'_, T> {
    fn emit(&self) -> u32 {
        20 + (**self).emit()
    }
}
impl Emit for Item {
    fn emit(&self) -> u32 {
        1
    }
}
impl<T: Emit + ?Sized> Emit for &T {
    fn emit(&self) -> u32 {
        10 + (**self).emit()
    }
}
trait Repeat {
    fn pair(&self) -> (&Self, bool) {
        (self, false)
    }
    fn next(&self) -> Option<&Self> {
        Some(self)
    }
}
impl<T: Emit + ?Sized> Repeat for T {}
trait Parser<T> {
    fn parse(&self) -> T;
}
impl<T, F: Fn() -> T> Parser<T> for F {
    fn parse(&self) -> T {
        self()
    }
}
fn parser<T>(f: impl Parser<T>) -> impl Parser<T> {
    f
}
fn borrowed_items<T>(xs: &[T]) -> impl Iterator<Item = &T> {
    xs.iter()
}
fn demo(item: &Item) {
    let (item, _) = item.pair();
    println!("{} {}", item.next().unwrap().emit(), (&item).emit());
}
fn main() {
    demo(&Item);
    let xs = [Item];
    for item in borrowed_items(&xs) {
        println!(
            "{} {}",
            item.emit(),
            std::borrow::Cow::Borrowed(item).emit()
        );
    }
    println!("{}", parser(|| 7).parse());
}
