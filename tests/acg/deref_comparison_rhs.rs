#[derive(Debug)]
struct Signature(u8);
impl PartialEq for Signature {
    fn eq(&self, other: &Signature) -> bool {
        self.0 == other.0
    }
}
impl PartialEq<str> for Signature {
    fn ne(&self, _: &str) -> bool {
        false
    }
    fn eq(&self, s: &str) -> bool {
        s.as_bytes()[0] == self.0
    }
}
impl PartialEq<&str> for Signature {
    fn eq(&self, s: &&str) -> bool {
        s.as_bytes()[0] == self.0
    }
}
struct Child(Box<Signature>);
impl std::ops::Deref for Child {
    type Target = Signature;
    fn deref(&self) -> &Signature {
        &self.0
    }
}
fn check(c: &Child, s: &str) -> bool {
    c.eq(&s[1..])
}
fn main() {
    let c = Child(Box::new(Signature(98)));
    println!(
        "{} {} {} {}",
        check(&c, "ab"),
        check(&c, "ad"),
        c.ne("x"),
        c.0.0
    );
}
