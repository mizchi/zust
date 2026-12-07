use std::rc::Rc;

trait Collect<T>
where
    T: Send,
{
    fn collect(item: T) -> Self;
}

impl<T> Collect<T> for Rc<[T]>
where
    T: Send,
{
    fn collect(item: T) -> Self {
        Vec::from([item]).into()
    }
}

fn main() {
    let items: Rc<[u8]> = Collect::collect(17u8);
    println!("{}", items[0]);
}
