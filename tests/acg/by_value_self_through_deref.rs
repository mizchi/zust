// A method that takes `self` by value, found on what the receiver derefs to: a Copy value is copied out (an `Rc<C>`,
// an `Rc<Option<u8>>`, an `Rc` of a Copy enum, a program's Deref to a Copy struct, a guard of a RefCell or a
// Mutex), and the copy leaves the original as it was.
use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug)]
struct C {
    v: u8,
    w: [u16; 3],
}

impl C {
    fn bump(mut self) -> u8 {
        self.v += 1;
        self.w[1] += 1;
        self.v
    }
}

trait Total {
    fn total(self) -> u16;
}

impl Total for C {
    fn total(self) -> u16 {
        self.w[0] + self.w[2]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum K {
    A,
    B,
}

impl K {
    fn flip(self) -> K {
        match self {
            K::A => K::B,
            K::B => K::A,
        }
    }
}

struct W {
    c: C,
}

impl Deref for W {
    type Target = C;
    fn deref(&self) -> &C {
        &self.c
    }
}

impl DerefMut for W {
    fn deref_mut(&mut self) -> &mut C {
        &mut self.c
    }
}

#[derive(Clone, Copy)]
struct Id(u32);

impl Id {
    fn raw(self) -> u32 {
        self.0
    }
}

struct Guard<'a> {
    id: &'a Id,
}

impl<'a> Deref for Guard<'a> {
    type Target = Id;
    fn deref(&self) -> &Id {
        self.id
    }
}

fn by_ref(w: &W) -> u8 {
    w.bump()
}

fn main() {
    let r = Rc::new(C { v: 3, w: [1, 2, 3] });
    println!("{} {} {:?} {}", r.bump(), r.bump(), r, r.total());

    let mut w = W { c: C { v: 7, w: [4, 5, 6] } };
    println!("{} {} {:?}", w.bump(), by_ref(&w), w.c);
    w.v = 9;
    println!("{} {}", w.bump(), w.total());

    let o = Rc::new(Some(3u8));
    let ks = vec![Rc::new(K::A), Rc::new(K::B)];
    println!("{} {:?} {:?}", o.unwrap(), o.map(|x| x + 1), ks.iter().map(|k| k.flip()).collect::<Vec<_>>());

    let i = Id(5);
    let gs = vec![Guard { id: &i }, Guard { id: &i }];
    println!("{}", gs.iter().map(|g| g.raw()).sum::<u32>());

    let cell = RefCell::new(C { v: 1, w: [0; 3] });
    let m = Mutex::new(K::A);
    println!("{} {:?} {:?}", cell.borrow().bump(), m.lock().unwrap().flip(), cell.borrow());
}
