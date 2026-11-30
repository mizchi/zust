// `self.a.hash(state); self.b.hash(state);` with `state: &mut H`: the built-in hash of an Option / a tuple reborrows the
// state, it does not move it (syn's gen/hash.rs)
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
pub struct Colon2;
impl Hash for Colon2 {
    fn hash<H: Hasher>(&self, _state: &mut H) {}
}
pub struct Args {
    pub colon2_token: Option<Colon2>,
    pub args: Vec<u8>,
    pub name: String,
}
impl Hash for Args {
    fn hash<H>(&self, state: &mut H)
    where
        H: Hasher,
    {
        self.colon2_token.hash(state);
        self.args.hash(state);
        self.name.hash(state);
    }
}
fn main() {
    let a = Args { colon2_token: Some(Colon2), args: vec![1, 2], name: "x".into() };
    let b = Args { colon2_token: None, args: vec![1, 2], name: "x".into() };
    let h = |x: &Args| {
        let mut s = DefaultHasher::new();
        x.hash(&mut s);
        s.finish()
    };
    println!("{}", h(&a) == h(&b));
}
