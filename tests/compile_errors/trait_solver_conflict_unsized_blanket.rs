trait Tag {}
impl<T: ?Sized> Tag for T {}
impl Tag for str {}
fn main() {}
