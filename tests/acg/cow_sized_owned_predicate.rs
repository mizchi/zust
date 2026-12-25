use std::borrow::Cow;
#[derive(Clone)]
enum Predicate {
    A(String),
}
fn bounds<'a>(items: &'a [Predicate]) -> Vec<Cow<'a, Predicate>> {
    let mut bounds = Vec::new();
    for item in items {
        let p = Predicate::A(String::from("owned"));
        bounds.push(Cow::Owned(p));
        bounds.push(Cow::Borrowed(item));
    }
    bounds
}
fn main() {
    println!("{}", bounds(&[Predicate::A(String::new())]).len());
}
