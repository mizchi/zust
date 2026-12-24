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
fn opt<N: Name>(n: Option<N>) -> String {
    n.unwrap().name()
}
fn main() {
    println!("{}", opt(Some(&S)));
}
