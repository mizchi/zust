// hashbrown 0.17's ScopeGuard as its RawTableInner::prepare_resize returns it: `Result<ScopeGuard<Self, impl FnMut(&mut
// Self) + 'a>, E>` of a generic fn, the declared type around the `impl` (`Self` in it the impl's type) filling what the
// body leaves open (E), then `new_table.growth_left -= ..` through its DerefMut, and the guard's Drop
use std::ops::{Deref, DerefMut};

struct ScopeGuard<T, F>
where
    F: FnMut(&mut T),
{
    dropfn: F,
    value: T,
}

fn guard<T, F>(value: T, dropfn: F) -> ScopeGuard<T, F>
where
    F: FnMut(&mut T),
{
    ScopeGuard { dropfn, value }
}

impl<T, F> Deref for ScopeGuard<T, F>
where
    F: FnMut(&mut T),
{
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T, F> DerefMut for ScopeGuard<T, F>
where
    F: FnMut(&mut T),
{
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

impl<T, F> Drop for ScopeGuard<T, F>
where
    F: FnMut(&mut T),
{
    fn drop(&mut self) {
        (self.dropfn)(&mut self.value);
    }
}

struct Inner {
    growth_left: usize,
    items: usize,
}

impl Inner {
    fn prepare<'a, A: std::fmt::Debug>(&self, tag: &'a A, lay: (u8, u8), cap: usize) -> Result<ScopeGuard<Self, impl FnMut(&mut Self) + 'a>, ()> {
        let t = Inner { growth_left: cap, items: 0 };
        Ok(guard(t, move |self_| println!("drop {:?} {:?} {} {}", tag, lay, self_.growth_left, self_.items)))
    }
    fn resize<A: std::fmt::Debug>(&mut self, a: &A, cap: usize) -> Result<usize, ()> {
        let mut new_table = self.prepare(a, (1, 2), cap)?;
        new_table.growth_left -= self.items;
        new_table.items = self.items;
        Ok(new_table.growth_left)
    }
}

fn main() {
    let mut g = guard(Inner { growth_left: 10, items: 0 }, |t: &mut Inner| println!("drop {} {}", t.growth_left, t.items));
    g.growth_left -= 3;
    g.items = 2;
    println!("{} {}", g.growth_left, g.items);
    println!("{:?}", Inner { growth_left: 0, items: 3 }.resize(&"r", 8));
}
