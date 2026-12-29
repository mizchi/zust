struct Vector<A, T>(A, T);
type Tag<T> = Vector<u8, T>;
trait Length {}
impl Length for u32 {}
trait Split: Parent {}
impl Split for Maker {}
trait Parent {
    fn parts<T: Length>(x: &[u8]) -> (&[Tag<T>], &[u8]);
}
struct Maker;
impl Parent for Maker {
    fn parts<T: Length>(x: &[u8]) -> (&[Tag<T>], &[u8]) {
        (&[], x)
    }
}
fn take(x: &[Tag<u32>]) {
    println!("{}", x.len());
}
struct Buf<K, N>(K, N);
impl<K: Split, N: Length> Buf<K, N> {
    fn probe(&mut self, mut b: &[u8], mut cb: impl FnMut(&[Tag<N>])) {
        if !b.is_empty() {
            let (_, r) = b.split_at(0);
            b = r;
        }
        let (xs, ys) = K::parts(b);
        if !xs.is_empty() {
            cb(xs);
        }
        println!("{}", ys.len());
    }
}
fn main() {
    use_generic();
    Buf(Maker, 0u32).probe(&[1], take);
}
struct Entry<A, T>(A, T);
trait Service<A> {
    fn items<T>(x: &[u8]) -> (&[Entry<A, T>], &[u8]);
}
struct Reader;
impl Service<u8> for Reader {
    fn items<T>(x: &[u8]) -> (&[Entry<u8, T>], &[u8]) {
        (&[], x)
    }
}
trait Source<X>: Service<X> {}
impl Source<u8> for Reader {}
fn check<K: Source<u8>, N>(x: &[u8], mut cb: impl FnMut(&[Entry<u8, N>])) {
    let (xs, ys) = K::items(x);
    cb(xs);
    println!("{}", ys.len());
}
fn use_generic() {
    check::<Reader, u32>(&[1, 2], |a| println!("{}", a.len()));
}
