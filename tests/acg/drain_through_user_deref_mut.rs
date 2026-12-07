// `g.drain(..)` of a Vec reached through a struct's own `DerefMut` (tokio's `shutdown_cores.lock().drain(..)` of its
// parking_lot guard wrapper, #743): the Vec's builtin `drain`, not a missing method of the slice the Vec derefs to
use std::ops::{Deref, DerefMut};

struct Guard<'a, T>(&'a mut T);

impl<'a, T> Deref for Guard<'a, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.0
    }
}

impl<'a, T> DerefMut for Guard<'a, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.0
    }
}

struct Core {
    n: usize,
}

fn main() {
    let mut v = vec![1, 2, 3, 4];
    let mut g = Guard(&mut v);
    g.push(5);
    let s: i32 = g.drain(1..3).sum();
    let rest: i32 = g.drain(..).sum();
    println!("{} {} {}", s, rest, v.len());

    let mut cores = vec![Box::new(Core { n: 3 }), Box::new(Core { n: 4 })];
    let mut g = Guard(&mut cores);
    let mut total: usize = 0;
    for mut core in g.drain(..) {
        core.n += 1;
        total += core.n;
    }
    println!("{} {}", total, cores.len());
}
