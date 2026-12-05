// A Vec's `AsRef<Vec<T>>` / `AsMut<Vec<T>>`, the Vec itself: by a bound through a supertrait (`trait VecU8:
// AsRef<Vec<u8>> + AsMut<Vec<u8>>`, also at `&mut Vec<u8>`), and by the expected type `&Vec<u8>` / `&mut Vec<u8>`
trait VecU8: AsRef<Vec<u8>> + AsMut<Vec<u8>> {}
impl VecU8 for Vec<u8> {}
impl VecU8 for &mut Vec<u8> {}
struct W<V> { vec: V, n: usize }
impl<V: VecU8> W<V> {
    fn new(mut vec: V) -> Self {
        let n = vec.as_mut().len();
        W { vec, n }
    }
    fn push(&mut self, b: u8) {
        let v: &mut Vec<u8> = self.vec.as_mut();
        v.push(b);
        self.n = self.vec.as_ref().len();
    }
    fn take(&mut self) -> Vec<u8> {
        std::mem::take(self.vec.as_mut())
    }
}
// (the receiver's own type parameter's bound: at A = B = Vec<u8>, `b.as_ref()` is B's slice)
fn measure<A: VecU8, B: AsRef<[u8]>>(a: A, b: B) -> (usize, usize) {
    (a.as_ref().len(), std::mem::size_of_val(b.as_ref()))
}
fn main() {
    println!("{:?}", measure(vec![0u8], vec![1u8, 2, 3]));
    let mut w = W::new(vec![1u8, 2]);
    w.push(3);
    println!("{} {:?}", w.n, w.vec);
    let mut backing = vec![9u8];
    let mut w2 = W::new(&mut backing);
    w2.push(8);
    let n = w2.n;
    println!("{} {:?}", n, w2.take());
    println!("{:?}", backing);
    let mut v = vec![1u8];
    let m: &mut Vec<u8> = v.as_mut();
    m.push(2);
    let r: &Vec<u8> = v.as_ref();
    println!("{:?}", r);
}
