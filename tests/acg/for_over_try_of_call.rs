trait Mk {
    type Iter: Iterator<Item = u8>;
    fn mk(&self) -> Result<Self::Iter, String>;
}
impl Mk for u8 {
    type Iter = std::vec::IntoIter<u8>;
    fn mk(&self) -> Result<std::vec::IntoIter<u8>, String> {
        Ok(vec![*self, 2].into_iter())
    }
}
impl Mk for &[u8] {
    type Iter = std::vec::IntoIter<u8>;
    fn mk(&self) -> Result<std::vec::IntoIter<u8>, String> {
        Ok(self.to_vec().into_iter())
    }
}
impl<T: Mk + ?Sized> Mk for &T {
    type Iter = T::Iter;
    fn mk(&self) -> Result<T::Iter, String> {
        (**self).mk()
    }
}
fn g<A: Mk>(a: A) -> Result<u8, String> {
    let mut last = 0;
    for x in a.mk()? {
        last = x;
    }
    Ok(last)
}
fn main() {
    let s: &[u8] = &[4, 9];
    println!("{:?} {:?} {:?}", g(5u8), g(s), g(&6u8));
}
