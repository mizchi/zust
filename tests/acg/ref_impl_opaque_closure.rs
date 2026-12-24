trait Name {
    fn name(&self) -> String;
}
struct S;
impl Name for S {
    fn name(&self) -> String {
        "S".into()
    }
}
impl<'a, T: ?Sized + Name> Name for &'a T {
    fn name(&self) -> String {
        format!("ref {}", (**self).name())
    }
}
fn make<'a>(s: &'a S) -> impl Name + 'a {
    s
}
fn main() {
    let s = S;
    let f = || make(&s);
    println!("{}", f().name());
}
