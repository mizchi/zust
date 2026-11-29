// A method that takes `self` by value, found on what the receiver derefs to, moves the value out from behind the
// deref (rustc's E0507): `MyBox(v).into_iter()` with MyBox's Deref, `Rc::new(v).into_iter()`
use std::ops::Deref;

struct MyBox<T>(T);

impl<T> Deref for MyBox<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

fn main() {
    let it = MyBox(vec![1, 2]).into_iter();
    let _ = it;
}
