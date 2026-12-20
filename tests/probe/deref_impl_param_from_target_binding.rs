// `impl<T: ?Sized, W: DerefMut<Target = T>> Deref for GenRefMut<W>` (dioxus's generational-box): T is no part of the
// self type, only the Target of W's Deref, here the prelude's RefMut (whose deref is an inherent method). A method
// call through the deref, a field read, `*g` and the explicit calls all take T from that binding
use std::cell::{RefCell, RefMut};
use std::ops::{Deref, DerefMut};

pub struct GenRefMut<W> {
    inner: W,
}

impl<T: ?Sized, W: DerefMut<Target = T>> Deref for GenRefMut<W> {
    type Target = T;
    fn deref(&self) -> &T {
        self.inner.deref()
    }
}

impl<T: ?Sized, W: DerefMut<Target = T>> DerefMut for GenRefMut<W> {
    fn deref_mut(&mut self) -> &mut T {
        self.inner.deref_mut()
    }
}

struct Eval {
    n: u32,
}

impl Eval {
    fn poll(&mut self) -> u32 {
        self.n += 1;
        self.n
    }
    fn peek(&self) -> u32 {
        self.n
    }
}

fn try_write(c: &RefCell<Eval>) -> Result<GenRefMut<RefMut<'_, Eval>>, ()> {
    c.try_borrow_mut().map(|inner| GenRefMut { inner }).map_err(|_| ())
}

fn main() {
    let c = RefCell::new(Eval { n: 1 });
    let r = match try_write(&c) {
        Ok(mut e) => e.poll() + e.peek(),
        Err(_) => 0,
    };
    let mut g = try_write(&c).unwrap();
    let busy = try_write(&c).is_err();
    let m: &mut Eval = GenRefMut::deref_mut(&mut g);
    m.n += 10;
    let v = GenRefMut::deref(&g).n;
    g.n += 1;
    let w = (*g).n + g.deref().peek();
    drop(g);
    println!("{} {} {} {} {}", r, busy, v, w, c.borrow().n);
}
