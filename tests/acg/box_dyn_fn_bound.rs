// A `Box<dyn Fn() -> T + Send + Sync>` is a `F: Fn() -> T` (std's `impl<Args, F: Fn<Args> + ?Sized> Fn<Args> for
// Box<F>`): regex-automata's `Pool<Cache, Box<dyn Fn() -> Cache + Send + Sync>>`, its guard reached through DerefMut
use std::ops::{Deref, DerefMut};
struct Cache(u32);
type CachePoolFn = Box<dyn Fn() -> Cache + Send + Sync>;
struct Pool<T, F = fn() -> T> {
    create: F,
    v: Option<T>,
}
struct PoolGuard<'a, T, F: Fn() -> T> {
    pool: &'a mut Pool<T, F>,
}
impl<T, F: Fn() -> T> Pool<T, F> {
    fn new(create: F) -> Pool<T, F> {
        Pool { create, v: None }
    }
    fn get(&mut self) -> PoolGuard<'_, T, F> {
        if self.v.is_none() {
            self.v = Some((self.create)());
        }
        PoolGuard { pool: self }
    }
}
impl<'a, T, F: Fn() -> T> Deref for PoolGuard<'a, T, F> {
    type Target = T;
    fn deref(&self) -> &T {
        self.pool.v.as_ref().unwrap()
    }
}
impl<'a, T, F: Fn() -> T> DerefMut for PoolGuard<'a, T, F> {
    fn deref_mut(&mut self) -> &mut T {
        self.pool.v.as_mut().unwrap()
    }
}
fn bump(c: &mut Cache) {
    c.0 += 1;
}
fn main() {
    let n = 7;
    let create: CachePoolFn = Box::new(move || Cache(n));
    let mut p = Pool::new(create);
    let mut g = p.get();
    println!("{}", g.0);
    bump(&mut g);
    println!("{}", g.0);
    let once: Box<dyn FnOnce() -> u8> = Box::new(|| 3);
    let call = |f: Box<dyn FnOnce() -> u8>| f() + 1;
    println!("{}", call(once));
}
