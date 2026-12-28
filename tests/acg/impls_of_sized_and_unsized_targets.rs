// An impl for `Pin<Box<F>>` is for a sized F: a `Pin<Box<dyn D>>` has the impl written for it, however the method is
// called and whatever other impls the trait has.
use std::pin::Pin;
use std::rc::Rc;

trait D {
    fn d(&self) -> u8 {
        1
    }
}
impl D for u8 {}

trait Ob<T> {
    fn go(self) -> usize;
    fn mk() -> usize;
}
impl<T, F: D> Ob<T> for &mut F {
    fn go(self) -> usize {
        90
    }
    fn mk() -> usize {
        91
    }
}
impl<T, F: D> Ob<T> for Pin<Box<F>> {
    fn go(self) -> usize {
        std::mem::size_of::<F>()
    }
    fn mk() -> usize {
        10
    }
}
impl<T> Ob<T> for Pin<Box<dyn D>> {
    fn go(self) -> usize {
        50
    }
    fn mk() -> usize {
        51
    }
}
impl<T, F: D> Ob<T> for Rc<F> {
    fn go(self) -> usize {
        20
    }
    fn mk() -> usize {
        21
    }
}
impl<T> Ob<T> for Rc<dyn D> {
    fn go(self) -> usize {
        60
    }
    fn mk() -> usize {
        61
    }
}

fn method<T, F: Ob<T>>(f: F) -> usize {
    f.go()
}
fn path<T, F: Ob<T>>(f: F) -> usize {
    <F as Ob<T>>::go(f) + F::mk() * 100
}

fn main() {
    let pinned = || Box::pin(3u8) as Pin<Box<dyn D>>;
    let shared = || Rc::new(3u8) as Rc<dyn D>;
    println!("{} {} {} {}", method::<u8, _>(Box::pin(3u8)), method::<u8, _>(pinned()), method::<u8, _>(Rc::new(3u8)), method::<u8, _>(shared()));
    println!("{} {} {} {}", path::<u8, _>(Box::pin(3u8)), path::<u8, _>(pinned()), path::<u8, _>(Rc::new(3u8)), path::<u8, _>(shared()));
    println!("{} {}", <Pin<Box<dyn D>> as Ob<u8>>::go(pinned()), <Rc<dyn D> as Ob<u8>>::go(shared()));
    println!("{} {}", Ob::<u8>::go(pinned()), Ob::<u8>::go(Rc::new(3u8)));
}
