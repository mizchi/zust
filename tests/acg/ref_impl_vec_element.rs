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
fn wrap<N: Name>(n: N) -> impl Name {
    n
}
fn test<N: Name>(a: N, b: N) {
    let explicit = vec![&S];
    let bounded = vec![a];
    let opaque = vec![wrap(b)];
    println!(
        "{} {} {}",
        explicit[0].name(),
        bounded[0].name(),
        opaque[0].name()
    );
}
fn main() {
    test(&S, &S);
    println!("{}", wrap(S).name());
}
