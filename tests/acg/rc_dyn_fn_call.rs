// A call through `Arc<dyn Fn>` / `Rc<dyn Fn>` (signal-hook-registry's `action(info)` over a map's values), through
// a reference to one, a `*` of one, and an Rc of a closure or of a fn pointer
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
type Action = Arc<dyn Fn(&i32) + Send + Sync>;
struct Slot {
    actions: BTreeMap<u32, Action>,
}
fn twice(x: i32) -> i32 {
    x * 2
}
fn apply<F: Fn(i32) -> i32>(f: Rc<F>, x: i32) -> i32 {
    f(x)
}
fn main() {
    let mut slot = Slot { actions: BTreeMap::new() };
    slot.actions.insert(1, Arc::new(|x: &i32| println!("a {}", x)));
    slot.actions.insert(2, Arc::new(|x: &i32| println!("b {}", x + 1)));
    let info = &5;
    for action in slot.actions.values() {
        action(info);
    }
    let one: Action = Arc::new(|x: &i32| println!("c {}", x));
    one(&7);
    let r = &one;
    r(&8);
    (*one)(&9);
    let add: Rc<dyn Fn(i32, i32) -> i32> = Rc::new(|a: i32, b: i32| a + b);
    let again = add.clone();
    println!("{} {}", add(1, 2), again(3, 4));
    let p: Rc<fn(i32) -> i32> = Rc::new(twice);
    println!("{}", p(21));
    let k = 3;
    println!("{}", apply(Rc::new(move |x| x + k), 4));
    let mut n = 0;
    let boxed: Rc<Box<dyn Fn(i32) -> i32>> = Rc::new(Box::new(|x: i32| x - 1));
    n += boxed(10);
    println!("{}", n);
}
