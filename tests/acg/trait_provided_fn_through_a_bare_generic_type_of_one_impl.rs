// A trait's default fn without self called through a generic type written without its arguments, `Vec::f(..)`,
// where one impl of the trait is for an instance of it (`impl ByteVec for Vec<u8>`): that instance's (bstr's
// `Vec::from_path_lossy(path)` in globset), also as a fn value, as `Vec::<u8>::twice` is
use std::borrow::Cow;
use std::path::Path;

mod ext {
    use std::borrow::Cow;
    use std::path::Path;
    mod private {
        pub trait Sealed {}
    }
    impl private::Sealed for Vec<u8> {}
    pub trait ByteVec: private::Sealed {
        fn from_os_str_lossy(s: &std::ffi::OsStr) -> Cow<'_, [u8]> {
            Cow::Borrowed(s.as_encoded_bytes())
        }
        fn from_path_lossy(path: &Path) -> Cow<'_, [u8]> {
            Vec::from_os_str_lossy(path.as_os_str())
        }
        fn twice(n: u8) -> Vec<u8> {
            vec![n; 2]
        }
        fn one(n: u8) -> Vec<u8>;
        fn chained(n: u8) -> Vec<u8> {
            let mut v = Self::one(n);
            v.extend(Vec::twice(n + 1));
            v
        }
        fn push_byte(&mut self, b: u8);
    }
    impl ByteVec for Vec<u8> {
        fn one(n: u8) -> Vec<u8> {
            vec![n]
        }
        fn push_byte(&mut self, b: u8) {
            self.push(b)
        }
    }
}
use ext::ByteVec;

struct Candidate<'a> {
    path: Cow<'a, [u8]>,
}

impl<'a> Candidate<'a> {
    fn new<P: AsRef<Path> + ?Sized>(path: &'a P) -> Candidate<'a> {
        Candidate::from_cow(Vec::from_path_lossy(path.as_ref()))
    }
    fn from_cow(path: Cow<'a, [u8]>) -> Candidate<'a> {
        Candidate { path }
    }
}

fn main() {
    let c = Candidate::new("a/b.rs");
    let borrowed = matches!(c.path, Cow::Borrowed(_));
    let mut v = c.path.into_owned();
    v.push_byte(b'!');
    println!("{:?} {}", String::from_utf8(v), borrowed);
    println!("{:?} {:?} {:?}", Vec::twice(3), Vec::one(4), Vec::chained(5));
    let f: fn(u8) -> Vec<u8> = Vec::twice;
    println!("{:?}", f(6));
    let ws: Vec<Vec<u8>> = (7..9).map(Vec::twice).collect();
    let us: Vec<Vec<u8>> = (1..3).map(Vec::<u8>::twice).collect();
    println!("{:?} {:?}", ws, us);
}
