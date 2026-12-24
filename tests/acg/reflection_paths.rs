use std::any::{type_name, type_name_of_val};

struct Outer<T>(T);

impl<T> Outer<T> {
    fn describe(&self) {
        fn local() {}
        fn name<U>(_: U) -> &'static str {
            type_name::<U>()
        }
        assert!(name(local).ends_with("::Outer<_>::describe::local"));
        assert_eq!(name::<fn()>(local), "fn()");
    }
}

fn invoke<F: FnOnce() -> T, T>(f: F) -> T {
    f()
}

fn main() {
    Outer(3).describe();
    let make = async || {};
    assert!(type_name_of_val(&make()).ends_with("::main::{{closure}}::{{closure}}"));
    assert!(type_name_of_val(&invoke(make)).ends_with("::{{closure}}::{{call_once}}"));
    assert_eq!(type_name::<fn(&str)>(), "fn(&'_ str)");
    assert_eq!(type_name::<fn(&'static str)>(), "fn(&str)");
    println!("ok");
}
