use std::any::{Any, TypeId};

struct View<'a>(&'a str);
fn borrow(s: &String) -> View<'_> { View(s) }
fn constant(_: &String) -> View<'static> { View("constant") }
fn id<T: 'static>() -> TypeId { TypeId::of::<T>() }

fn lookup(value: &dyn Any, key: String) -> Option<&'static str> {
    value.downcast_ref::<fn(&String) -> View<'static>>().map(|f| f(&key).0)
}

fn main() {
    let first: Box<dyn Any> = Box::new(borrow as fn(&String) -> View);
    let second: Box<dyn Any> = Box::new(constant as fn(&String) -> View<'static>);
    assert!(first.is::<fn(&String) -> View>());
    assert!(!second.is::<fn(&String) -> View>());
    assert_ne!(id::<fn(&String) -> View>(), id::<fn(&String) -> View<'static>>());
    assert_eq!(id::<fn(&String) -> View>(), id::<for<'a> fn(&'a String) -> View<'a>>());
    assert_eq!(lookup(&*first, String::from("a")), None);
    assert_eq!(lookup(&*second, String::from("b")), Some("constant"));
    println!("ok");
}
