// Debug of std types whose paths the compiler writes under other names before it chooses the prelude: a program's
// `std::iter::Once` is `__I1` and `btree_map::IterMut` is `__BtIMu` by then. Their Debug impls are still chosen for
// a program that names them, and print as std's do.
use std::collections::btree_map;
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::iter::Once;

fn show<X: Debug>(what: &str, x: X) {
    println!("{what}: {x:?}");
}

fn main() {
    let mut m = BTreeMap::new();
    m.insert(2, "b");
    m.insert(1, "a");
    let mut it: btree_map::IterMut<i32, &str> = m.iter_mut();
    show("iter_mut", &it);
    if let Some((_, v)) = it.next() {
        *v = "z";
    }
    show("iter_mut after next", &it);
    drop(it);
    println!("{m:?}");

    let one: Once<u8> = std::iter::once(7);
    show("once", &one);
    let mut gone: std::iter::Once<&str> = std::iter::once("x");
    gone.next();
    show("once after next", gone);
}
