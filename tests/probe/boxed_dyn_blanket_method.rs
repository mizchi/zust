trait Target {}
impl Target for dyn FnMut() {}
trait IntoCall<T: ?Sized> {
    fn unsize(self: Box<Self>) -> Box<T>;
}
impl<T: ?Sized + Target> IntoCall<T> for T {
    fn unsize(self: Box<Self>) -> Box<T> {
        self
    }
}
fn wrap<T: ?Sized>(data: Box<impl IntoCall<T> + ?Sized>) -> Box<T> {
    data.unsize()
}
fn main() {
    let f: Box<dyn FnMut()> = Box::new(|| println!("ok"));
    let mut f = wrap::<dyn FnMut()>(f);
    f();
}
