use std::{ops::DerefMut, pin::Pin};

// An unrelated trait with an associated type of the same name.
trait Other {
    type Target;
}
impl<T> Other for T {
    type Target = T;
}

trait Finished {
    fn done(&self) -> bool;
}

impl<F: Finished + ?Sized + Unpin> Finished for &mut F {
    fn done(&self) -> bool {
        <F as Finished>::done(&**self)
    }
}
impl<P> Finished for Pin<P>
where
    P: DerefMut + Unpin,
    P::Target: Finished,
{
    fn done(&self) -> bool {
        <P::Target as Finished>::done(&**self)
            && <<P as std::ops::Deref>::Target as Finished>::done(&**self)
    }
}

struct Work(u32);
impl Finished for Work {
    fn done(&self) -> bool {
        self.0 == 42
    }
}

fn main() {
    let mut work = Work(42);
    let pin = Pin::new(&mut work);
    println!("{}", pin.done());
}
