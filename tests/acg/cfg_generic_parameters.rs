// Removing a final generic parameter must leave the end of the list and the body intact.
trait Value {
    fn value(&self) -> u32;
}

struct View<'a, #[cfg(all())] T, #[cfg(any())] U>(&'a T);
impl<'a, #[cfg(all())] T: Copy, #[cfg(any())] T> Value for View<'a, T> {
    fn value(&self) -> u32 {
        let _copy = *self.0;
        8
    }
}

fn apply<
    #[cfg(any())] const N: usize,
    F: Fn() -> u32,
    #[allow(dead_code)]
    #[cfg(any())] G: Fn(u32, u32) -> Result<u32, ()>,
>(
    f: F,
) -> u32 {
    f()
}

#[derive(Debug)]
enum State {
    Done,
}

fn main() {
    println!("{}", apply(|| View(&4u32).value()));
    println!("{:?}", State::Done);
}
