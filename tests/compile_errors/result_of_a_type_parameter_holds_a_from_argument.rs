// invalid: the type parameter can hold the argument's borrow through its bound
fn make<'a, T: From<&'a [u8]>>(x: &'a [u8], _n: u8) -> T {
    T::from(x)
}
struct B(Vec<u8>);
impl B {
    fn get(&self) -> &[u8] {
        &self.0
    }
}
fn main() {
    let b = B(vec![1]);
    let t: &[u8] = make(b.get(), 1);
    drop(b);
    println!("{t:?}");
}
