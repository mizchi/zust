// A Pin the program makes with `Box::pin` but does not name hashes as what it points to, as std's
// `impl<Ptr: Deref<Target: Hash>> Hash for Pin<Ptr>` does (a Box hashes as its target). A bound alone
// on such a Pin is in tests/regionck.rs (part212_std_impls_through_bounds)
use std::hash::{DefaultHasher, Hash, Hasher};

fn h<T: Hash>(t: T) -> u64 {
    let mut s = DefaultHasher::new();
    t.hash(&mut s);
    s.finish()
}

fn main() {
    println!("{}", h(Box::pin(1i32)) == h(1i32));
    println!("{}", h(Box::pin(String::from("a"))) == h(String::from("a")));
    println!("{}", h(Box::pin(1i32)) == h(2i32));
}
