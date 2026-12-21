trait Decode {
    fn read(self, buf: &mut [u8])
    where
        Self: Sized;
    fn boxed(self: Box<Self>, buf: &mut [u8]);
}
impl<T: ?Sized + Decode> Decode for Box<T> {
    fn read(self, buf: &mut [u8]) {
        T::boxed(self, buf)
    }
    fn boxed(self: Box<Self>, buf: &mut [u8]) {
        T::boxed(*self, buf)
    }
}
struct S(u8);
impl Drop for S {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
impl Decode for S {
    fn read(self, buf: &mut [u8]) {
        buf[0] = self.0;
    }
    fn boxed(self: Box<Self>, buf: &mut [u8]) {
        (*self).read(buf);
    }
}
fn main() {
    let mut arr = [0u8];
    let s: Box<dyn Decode> = Box::new(S(3));
    s.read(&mut arr);
    println!("{}", arr[0]);
    let s: Box<dyn Decode> = Box::new(S(4));
    Box::new(s).read(&mut arr);
    println!("{}", arr[0]);
}
