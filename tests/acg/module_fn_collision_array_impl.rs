// A free fn whose name two modules define, beside a trait method of that name in an impl for an array type
// (regex's `impl<const N: usize> Replacer for [u8; N] { fn no_expansion(..) { no_expansion(self) } }`): the method
// keeps its name; only the free fn is renamed
mod bytes {
    pub trait Replacer {
        fn no_expansion(&mut self) -> Option<u8> { None }
    }
    impl<'a, const N: usize> Replacer for &'a [u8; N] {
        fn no_expansion(&mut self) -> Option<u8> { no_expansion(*self) }
    }
    impl<const N: usize> Replacer for [u8; N] {
        fn no_expansion(&mut self) -> Option<u8> { no_expansion(self) }
    }
    fn no_expansion<T: AsRef<[u8]>>(t: &T) -> Option<u8> { t.as_ref().first().copied() }
}
mod string {
    pub trait Replacer {
        fn no_expansion(&mut self) -> Option<char> { None }
    }
    impl<'a> Replacer for &'a str {
        fn no_expansion(&mut self) -> Option<char> { no_expansion(self) }
    }
    fn no_expansion<T: AsRef<str>>(t: &T) -> Option<char> { t.as_ref().chars().next() }
}
use bytes::Replacer;
fn main() {
    let mut a = [7u8, 2];
    let mut s = "xy";
    println!("{:?} {:?}", a.no_expansion(), string::Replacer::no_expansion(&mut s));
}
