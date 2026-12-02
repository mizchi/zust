use std::any::{type_name, Any, TypeId};

trait Name { fn name(&self) -> &'static str; }
impl<T: ?Sized> Name for T {
    fn name(&self) -> &'static str { type_name::<T>() }
}
trait SizedName { fn sized_name(&self) -> &'static str; }
impl<T> SizedName for T {
    fn sized_name(&self) -> &'static str { type_name::<T>() }
}
fn generic<T: Name + ?Sized>(x: &T) -> &'static str { x.name() }
fn type_of<T: Any + ?Sized>(x: &T) -> TypeId { x.type_id() }

fn main() {
    let text: &str = "abc";
    let bytes: &[u8] = &[1];
    println!("{} {} {} {} {}", text.name(), generic(text), bytes.name(), generic(bytes), 5u8.name());
    println!("{} {} {}", text.sized_name(), text.type_id() == TypeId::of::<str>(), type_of(text) == TypeId::of::<str>());
}
