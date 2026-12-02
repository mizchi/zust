use std::ops::{Index, IndexMut};
// A struct's own Index / IndexMut that give different entries: `items[K].update()` with `update(&mut self)` is
// IndexMut's, `items[K].get()` with `get(&self)` Index's; and `&self[1]` inside `impl Index<K> for Vec<u32>` is the
// Vec's own usize index, not the impl's key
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
struct Items(Vec<Box<Counter>>);
impl Index<K> for Items {
    type Output = Box<Counter>;
    fn index(&self, _: K) -> &Box<Counter> {
        &self.0[0]
    }
}
impl IndexMut<K> for Items {
    fn index_mut(&mut self, _: K) -> &mut Box<Counter> {
        &mut self.0[1]
    }
}
fn main_items() {
    let mut items = Items(vec![Box::new(Counter(10)), Box::new(Counter(20))]);
    items[K].update();
    items[K].update();
    println!("{} {} {}", items.0[0].get(), items.0[1].get(), items[K].get());
}
#[derive(Clone, Copy)]
struct K2(usize);
impl Index<K2> for Vec<u32> {
    type Output = u32;
    fn index(&self, k: K2) -> &u32 {
        let _ = k;
        &self[1]
    }
}
fn main_vec() {
    let v = vec![1u32, 2, 3];
    let i = 0;
    println!("{} {} {}", v[K2(0)], v[i], v[2]);
}
fn main() {
    main_items();
    main_vec();
}
