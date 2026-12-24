// `x.as_ref()` in a generic body by the bound `P: AsRef<X>`, X a type of the program's with impls for [u8], str and
// String: the program's impl at a `&[u8]`, a `&str` or a String, not std's own AsRef of the sequence
mod bytes {
    use std::marker::PhantomData;
    pub trait Encoding { const SEP: u8; }
    pub struct Unix;
    impl Encoding for Unix { const SEP: u8 = b'/'; }
    #[repr(transparent)]
    pub struct Path<T: Encoding> { _encoding: PhantomData<T>, inner: [u8] }
    impl<T: Encoding> Path<T> {
        pub fn new<S: AsRef<[u8]> + ?Sized>(s: &S) -> &Self { unsafe { &*(s.as_ref() as *const [u8] as *const Self) } }
        pub fn as_bytes(&self) -> &[u8] { &self.inner }
        pub fn rebuilt(&self) -> PathBuf<T> {
            let mut path = PathBuf::<T>::new();
            for part in self.inner.split(|b| *b == T::SEP) {
                let bytes: &[u8] = part;
                path.push(bytes);
            }
            path
        }
    }
    impl<T: Encoding> AsRef<Path<T>> for [u8] {
        fn as_ref(&self) -> &Path<T> { Path::new(self) }
    }
    impl<T: Encoding> AsRef<Path<T>> for Path<T> {
        fn as_ref(&self) -> &Path<T> { self }
    }
    pub struct PathBuf<T: Encoding> { _encoding: PhantomData<T>, inner: Vec<u8> }
    impl<T: Encoding> PathBuf<T> {
        pub fn new() -> Self { PathBuf { _encoding: PhantomData, inner: Vec::new() } }
        pub fn push<P: AsRef<Path<T>>>(&mut self, path: P) {
            if !self.inner.is_empty() { self.inner.push(T::SEP); }
            self.inner.extend_from_slice(path.as_ref().as_bytes());
        }
    }
    pub fn demo() {
        let p: &Path<Unix> = Path::new("a/b/c");
        let b = p.rebuilt();
        println!("{:?}", String::from_utf8_lossy(&b.inner));
        let mut q = PathBuf::<Unix>::new();
        q.push(&b"x"[..]);
        q.push(p);
        println!("{:?}", String::from_utf8_lossy(&q.inner));
    }
}
mod text {
    use std::marker::PhantomData;
    pub trait Utf8Encoding { const SEP: char; }
    pub struct Unix;
    impl Utf8Encoding for Unix { const SEP: char = '/'; }
    #[repr(transparent)]
    pub struct Utf8Path<T: Utf8Encoding> { _encoding: PhantomData<T>, inner: str }
    impl<T: Utf8Encoding> Utf8Path<T> {
        pub fn new<S: AsRef<str> + ?Sized>(s: &S) -> &Self { unsafe { &*(s.as_ref() as *const str as *const Self) } }
        pub fn as_str(&self) -> &str { &self.inner }
    }
    impl<T: Utf8Encoding> AsRef<Utf8Path<T>> for str {
        fn as_ref(&self) -> &Utf8Path<T> { Utf8Path::new(self) }
    }
    impl<T: Utf8Encoding> AsRef<Utf8Path<T>> for String {
        fn as_ref(&self) -> &Utf8Path<T> { Utf8Path::new(self.as_str()) }
    }
    impl<T: Utf8Encoding> AsRef<Utf8Path<T>> for Utf8Path<T> {
        fn as_ref(&self) -> &Utf8Path<T> { self }
    }
    pub struct Utf8PathBuf<T: Utf8Encoding> { _encoding: PhantomData<T>, inner: String }
    impl<T: Utf8Encoding> Utf8PathBuf<T> {
        pub fn new() -> Self { Utf8PathBuf { _encoding: PhantomData, inner: String::new() } }
        pub fn push<P: AsRef<Utf8Path<T>>>(&mut self, path: P) {
            if !self.inner.is_empty() { self.inner.push(T::SEP); }
            self.inner.push_str(path.as_ref().as_str());
        }
    }
    pub fn demo() {
        let p: &Utf8Path<Unix> = Utf8Path::new("a/b");
        let mut q = Utf8PathBuf::<Unix>::new();
        q.push("x");
        q.push(p);
        q.push(String::from("y"));
        q.inner.shrink_to(1);
        println!("{} {} {}", q.inner, p.as_str(), q.inner.capacity() >= q.inner.len());
    }
}
fn main() {
    bytes::demo();
    text::demo();
}
