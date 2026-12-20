struct Wrap<T>(T);
impl<T> std::ops::Deref for Wrap<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}
impl<T> std::ops::DerefMut for Wrap<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}
fn ptr_mut<T>(p: &mut T) -> *mut T {
    p
}
fn write(p: *mut u8) {
    unsafe {
        *p = 18;
    }
}
fn main() {
    let mut w = Wrap(12u8);
    write(ptr_mut(&mut w));
    println!("{}", w.0);
}
