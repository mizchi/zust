// Both blanket traits have a default method with the same name.
// A closure accepting &mut i32 cannot be called with &u8.
trait Inspect: Sized {
    fn apply(&mut self, _: i32) -> i32 {
        17
    }
}
trait Consume<I>: Sized {
    fn apply(&mut self, mut input: I) -> i32 {
        self.do_it(&mut input)
    }
    fn do_it(&mut self, i: &mut I) -> i32;
}
impl<F, T> Inspect for F where F: FnOnce(&u8) -> T {}
impl<F, I> Consume<I> for F
where
    F: FnMut(&mut I) -> i32,
{
    fn do_it(&mut self, i: &mut I) -> i32 {
        self(i)
    }
}
fn main() {
    let mut f = |v: &mut i32| *v + 3;
    println!("{}", f.apply(39));
}
