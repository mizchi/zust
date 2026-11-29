// `Rc::get_mut` while it is the one Rc, `Rc::make_mut` (in place on the one Rc, else a clone that this Rc becomes, the
// others keeping the old value), `Rc::as_ptr`: proc-macro2's rcvec.rs (`RcVec::get_mut` / `make_mut` / `make_owned`)
use std::mem;
use std::rc::Rc;

struct RcVec<T> {
    inner: Rc<Vec<T>>,
}

impl<T: Clone> RcVec<T> {
    fn push_shared(&mut self, x: T) {
        Rc::make_mut(&mut self.inner).push(x);
    }

    fn get_mut(&mut self) -> Option<&mut Vec<T>> {
        Rc::get_mut(&mut self.inner)
    }

    fn make_owned(mut self) -> Vec<T> {
        if let Some(owned) = Rc::get_mut(&mut self.inner) {
            mem::take(owned)
        } else {
            (*self.inner).clone()
        }
    }
}

fn main() {
    let mut a = RcVec { inner: Rc::new(vec![1, 2]) };
    println!("{}", a.get_mut().is_some());
    a.get_mut().unwrap().push(3);
    let b = RcVec { inner: Rc::clone(&a.inner) };
    println!("{} {}", a.get_mut().is_none(), Rc::strong_count(&a.inner));
    // (make_mut clones the shared Vec: b keeps the old one)
    a.push_shared(4);
    println!("{:?} {:?} {} {}", a.inner, b.inner, Rc::strong_count(&a.inner), Rc::strong_count(&b.inner));
    // (and on the one Rc it changes it in place)
    let before = Rc::as_ptr(&a.inner);
    a.push_shared(5);
    println!("{} {:?}", Rc::as_ptr(&a.inner) == before, a.inner);
    let shared = RcVec { inner: Rc::clone(&b.inner) };
    let owned_b = b.make_owned();
    let owned_a = a.make_owned();
    println!("{:?} {:?} {}", owned_a, owned_b, Rc::strong_count(&shared.inner));
    let mut n = Rc::new(String::from("x"));
    Rc::make_mut(&mut n).push('y');
    *Rc::get_mut(&mut n).unwrap() += "z";
    println!("{}", n);
}
