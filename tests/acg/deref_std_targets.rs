use std::{
    collections::HashMap,
    rc::Rc,
    sync::{Arc, LazyLock},
};
struct S(String);
impl std::ops::Deref for S {
    type Target = String;
    fn deref(&self) -> &String {
        &self.0
    }
}
struct M(f64);
impl std::ops::Deref for M {
    type Target = f64;
    fn deref(&self) -> &f64 {
        &self.0
    }
}
static T: LazyLock<HashMap<&str, u32>> = LazyLock::new(|| HashMap::from([("b", 2u32)]));
fn main() {
    let r = Rc::new(String::from("ab"));
    let a = Arc::new(String::from(" ab "));
    println!(
        "{} {} {} {} {} {}",
        Box::new(String::from("a")).to_uppercase(),
        r.to_uppercase(),
        a.trim(),
        S("s".into()).to_uppercase(),
        M(-4.).abs(),
        T["b"]
    );
}
