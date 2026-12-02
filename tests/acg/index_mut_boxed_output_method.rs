// `items[K].update()` of a `Box<Counter>` output and `Counter::update(&mut self)`: the Box the receiver walk
// dereferences decides too, so the place is IndexMut's; `items[K].get()` with `&self` is Index's (the two impls
// give different entries here)
use std::ops::{Index, IndexMut};
#[derive(Clone, Copy)]
struct K;
struct Counter(u32);
impl Counter {
    fn update(&mut self) {
        self.0 += 1;
    }
    fn get(&self) -> u32 {
        self.0
    }
}
impl Index<K> for Vec<Box<Counter>> {
    type Output = Box<Counter>;
    fn index(&self, _: K) -> &Box<Counter> {
        self.first().unwrap()
    }
}
impl IndexMut<K> for Vec<Box<Counter>> {
    fn index_mut(&mut self, _: K) -> &mut Box<Counter> {
        self.last_mut().unwrap()
    }
}
fn main() {
    let mut items = vec![Box::new(Counter(10)), Box::new(Counter(20))];
    items[K].update();
    items[K].update();
    println!("{} {} {}", items.first().unwrap().get(), items.last().unwrap().get(), items[K].get());
}
