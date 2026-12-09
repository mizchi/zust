// A str method called on `(**c)` / `(*c)` of a `&Box<str>` / `&Arc<str>` / `Box<str>`: the unsized str itself as the
// receiver, by a reference to it (`&**c`), and by a `&mut` where the owner gives one (`Box<str>`'s make_ascii_uppercase)
use std::rc::Rc;
use std::sync::Arc;
fn a(c: &Arc<str>) -> usize { (**c).len() }
fn b(c: &Box<str>) -> String { (**c).to_owned() }
fn d(c: &Box<str>) -> String { (*c).to_string() }
fn e(c: &Arc<str>) -> String { c.as_ref().to_owned() }
fn k(c: &&str) -> String { (**c).to_owned() }
fn r(c: &Rc<str>) -> bool { (**c).starts_with('a') }
fn up(mut c: Box<str>) -> String { (*c).make_ascii_uppercase(); (*c).to_owned() }
fn main() {
    let x: Arc<str> = Arc::from("ab");
    let y: Box<str> = Box::from("cd");
    let z: Rc<str> = Rc::from("ax");
    println!("{} {} {} {} {} {}", a(&x), b(&y), d(&y), e(&x), k(&"z"), r(&z));
    println!("{}", up(Box::from("ab")));
}
