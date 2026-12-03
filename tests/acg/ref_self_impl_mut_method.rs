// A `&mut self` method of a trait implemented for a reference type, called on a local holding the reference: the
// call takes `&mut r`, so r is a place in memory
use std::borrow::Cow;

struct S(u8);
trait Tr {
    fn go(&mut self) -> u8;
}
impl Tr for S {
    fn go(&mut self) -> u8 {
        1
    }
}
impl<'a> Tr for &'a S {
    fn go(&mut self) -> u8 {
        2 + self.0
    }
}

trait Replacer {
    fn replace_append(&mut self, dst: &mut String);
}
impl<'a> Replacer for &'a str {
    fn replace_append(&mut self, dst: &mut String) {
        dst.push_str(self);
    }
}
impl<'a> Replacer for &'a Cow<'a, str> {
    fn replace_append(&mut self, dst: &mut String) {
        self.as_ref().replace_append(dst)
    }
}

fn main() {
    let s = S(5);
    let mut r = &s;
    println!("{}", r.go());
    let mut o = S(0);
    println!("{}", o.go());
    let mut out = String::new();
    let c: Cow<str> = Cow::Owned("cd".to_string());
    let mut rc = &c;
    rc.replace_append(&mut out);
    let b: Cow<str> = Cow::Borrowed("ab");
    let mut rb = &b;
    rb.replace_append(&mut out);
    println!("{}", out);
}
