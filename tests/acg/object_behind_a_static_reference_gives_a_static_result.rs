// A method of an object reached through a local holding `&'static dyn Tr` (`let r = &m[0]; r.g()`): the result borrows
// what the reference points to, not the local or the container it was read from.

use std::any::Any;
use std::collections::HashMap;
use std::sync::RwLock;

trait Get {
    fn get(&self) -> &i32;
}
impl Get for i32 {
    fn get(&self) -> &i32 {
        self
    }
}

fn named(m: Vec<&'static dyn Get>) -> &'static i32 {
    let r = &m[0];
    let q = r.get();
    q
}

fn at_once(m: Vec<&'static dyn Get>) -> &'static i32 {
    let r = &m[0];
    r.get()
}

fn downcast(m: Vec<&'static (dyn Any + Send + Sync)>) -> Option<&'static i32> {
    let r = &m[0];
    let api = r.downcast_ref::<i32>().expect("an i32");
    Some(api)
}

fn behind_a_guard(m: &RwLock<HashMap<i32, &'static (dyn Any + Send + Sync)>>) -> Option<&'static i32> {
    let w = m.write().unwrap();
    if let Some(r) = w.get(&1) {
        let q = r.downcast_ref::<i32>().expect("an i32");
        return Some(q);
    }
    None
}

fn main() {
    println!("{} {}", named(vec![&3i32]), at_once(vec![&4i32]));
    println!("{:?}", downcast(vec![&5i32]));
    let mut m: HashMap<i32, &'static (dyn Any + Send + Sync)> = HashMap::new();
    m.insert(1, &6i32);
    println!("{:?}", behind_a_guard(&RwLock::new(m)));
}
