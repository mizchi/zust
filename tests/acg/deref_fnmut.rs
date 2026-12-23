use std::ops::{Deref, DerefMut};
struct Call<'a, T: FnMut() -> i32 + ?Sized + 'static>(&'a mut T);
impl<'a, T: FnMut() -> i32 + ?Sized + 'static> Deref for Call<'a, T> {
    type Target = dyn FnMut() -> i32 + 'a;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl<'a, T: FnMut() -> i32 + ?Sized + 'static> DerefMut for Call<'a, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
fn main() {
    let mut x = 1;
    let mut f = move || {
        x += 1;
        x
    };
    let mut c = Call(&mut f);
    println!("{} {}", c(), c());
}
