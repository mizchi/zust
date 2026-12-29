//! Of the impls of a trait for a number or a raw pointer, the arguments that the parameter's bound writes choose, also
//! where the result is used before it is returned
trait Conv<P> {
    fn conv(self) -> Option<P>;
}
impl Conv<u8> for i32 {
    fn conv(self) -> Option<u8> {
        Some(8)
    }
}
impl Conv<u16> for i32 {
    fn conv(self) -> Option<u16> {
        Some(16)
    }
}
impl Conv<String> for i32 {
    fn conv(self) -> Option<String> {
        Some("s".into())
    }
}
impl<T> Conv<Vec<T>> for *const T {
    fn conv(self) -> Option<Vec<T>> {
        None
    }
}
impl Conv<Vec<char>> for *const u8 {
    fn conv(self) -> Option<Vec<char>> {
        Some(vec!['c'])
    }
}
#[derive(Debug)]
struct W<P>(P);
impl<P> W<P> {
    fn a<V: Conv<P>>(v: V) -> Option<Self> {
        v.conv().map(Self)
    }
    fn b<V: Conv<P>>(v: V) -> Option<Self> {
        let p = v.conv();
        p.map(W)
    }
    fn c<V: Conv<P>>(v: V) -> Option<Self> {
        let p = v.conv()?;
        Some(W(p))
    }
    fn d<V: Conv<P>>(v: V) -> Option<(P, u8)> {
        v.conv().map(|p| (p, 1))
    }
}
fn main() {
    println!(
        "{:?} {:?} {:?}",
        W::<u8>::a(1i32),
        W::<u16>::a(1i32),
        W::<String>::a(1i32)
    );
    println!(
        "{:?} {:?} {:?}",
        W::<u8>::b(1i32),
        W::<u16>::b(1i32),
        W::<String>::b(1i32)
    );
    println!(
        "{:?} {:?} {:?}",
        W::<u8>::c(1i32),
        W::<u16>::c(1i32),
        W::<String>::c(1i32)
    );
    println!(
        "{:?} {:?} {:?}",
        W::<u8>::d(1i32),
        W::<u16>::d(1i32),
        W::<String>::d(1i32)
    );
    let x = 3u8;
    println!(
        "{:?} {:?}",
        W::<Vec<u8>>::a(&x as *const u8),
        W::<Vec<char>>::a(&x as *const u8)
    );
    println!(
        "{:?} {:?}",
        W::<Vec<u8>>::b(&x as *const u8),
        W::<Vec<char>>::b(&x as *const u8)
    );
    println!(
        "{:?} {:?}",
        W::<Vec<u8>>::d(&x as *const u8),
        W::<Vec<char>>::d(&x as *const u8)
    );
}
