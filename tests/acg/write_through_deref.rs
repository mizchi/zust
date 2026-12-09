// write! into a writer reached through Deref: RefMut, MutexGuard, Box, a type of the program's, through a `&mut` too
use std::cell::RefCell;
use std::fmt::Write as FW;
use std::ops::{Deref, DerefMut};
use std::sync::Mutex;
struct G(String);
impl Deref for G { type Target = String; fn deref(&self) -> &String { &self.0 } }
impl DerefMut for G { fn deref_mut(&mut self) -> &mut String { &mut self.0 } }
fn boxed(b: &mut Box<String>) { write!(b, "b{}", 1).unwrap(); }
fn guard(g: &mut std::cell::RefMut<String>) { write!(g, "g").unwrap(); }
fn main() {
    let c = RefCell::new(String::new());
    write!(c.borrow_mut(), "a{}", 1).unwrap();
    writeln!(c.borrow_mut(), "b").unwrap();
    {
        let mut g = c.borrow_mut();
        guard(&mut g);
        write!(&mut g, "h").unwrap();
    }
    let m = Mutex::new(String::new());
    write!(m.lock().unwrap(), "m{}", 2).unwrap();
    let mut g = G(String::new());
    write!(g, "g{}", 3).unwrap();
    let mut b = Box::new(String::new());
    write!(b, "x{}", 4).unwrap();
    boxed(&mut b);
    let v = RefCell::new(Vec::<u8>::new());
    {
        use std::io::Write;
        write!(v.borrow_mut(), "w{}", 5).unwrap();
    }
    println!("{:?} {:?} {:?} {:?} {:?}", c.borrow(), m.lock().unwrap(), g.0, b, String::from_utf8(v.borrow().clone()).unwrap());
}
