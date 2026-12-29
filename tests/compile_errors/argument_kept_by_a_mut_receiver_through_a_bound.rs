// An argument whose bound's trait takes the receiver's lifetime (`F: Put<'l>` of `Env<'l>`) may be stored in the
// receiver: it stays borrowed after the call, though the result does not name its type.
struct Env<'l>(Option<&'l str>);
trait Put<'l> {
    fn put(self, env: &mut Env<'l>);
}
impl<'l> Put<'l> for &'l String {
    fn put(self, env: &mut Env<'l>) {
        env.0 = Some(self);
    }
}
impl<'l> Env<'l> {
    fn set<O: AsRef<str>, F: Put<'l>>(&mut self, o: O, f: F) -> usize {
        f.put(self);
        o.as_ref().len()
    }
}
fn main() {
    let s = String::from("a");
    let mut env = Env(None);
    env.set("b", &s);
    drop(s);
    println!("{:?}", env.0);
}
