// The impls that `P: From<X>` tells apart, for types of std's: clap's value_parser!, which probes `&&W<P>`, `&W<P>`, `W<P>`

pub struct W<T>(std::marker::PhantomData<T>);

mod dep {
    // (what a projection gives is of a Zip: this impl is none of f64's)
    pub struct Zip<T>(pub T);
    impl<A: IntoIterator> From<(A,)> for Zip<(A::IntoIter,)> {
        fn from(t: (A,)) -> Self {
            Zip((t.0.into_iter(),))
        }
    }
    pub struct Half(pub u16);
    impl From<Half> for f64 {
        fn from(h: Half) -> f64 {
            h.0 as f64 / 2.0
        }
    }
}

mod probe {
    use crate::W;
    pub trait OfString {
        fn parser(&self) -> &'static str;
    }
    impl<P: From<String>> OfString for &&&W<P> {
        fn parser(&self) -> &'static str {
            let _made: fn(String) -> P = |s| P::from(s);
            "From<String>"
        }
    }
    pub trait OfByte {
        fn parser(&self) -> &'static str;
    }
    impl<P: From<u8>> OfByte for &&W<P> {
        fn parser(&self) -> &'static str {
            let _made: fn(u8) -> P = |s| P::from(s);
            "From<u8>"
        }
    }
    pub trait OfPair {
        fn parser(&self) -> &'static str;
    }
    impl<P: From<(std::net::Ipv4Addr, u16)>> OfPair for &W<P> {
        fn parser(&self) -> &'static str {
            "From<(Ipv4Addr, u16)>"
        }
    }
    pub trait OfText {
        fn parser(&self) -> &'static str;
    }
    impl<P: std::str::FromStr> OfText for W<P> {
        fn parser(&self) -> &'static str {
            "FromStr"
        }
    }
}

macro_rules! parser {
    ($($t:ty),*) => {{
        use crate::probe::*;
        $(println!("{}: {}", stringify!($t), (&&&&W::<$t>(std::marker::PhantomData)).parser());)*
    }};
}

fn main() {
    parser!(String, f64, f32, u8, u16, usize, i8, bool, char);
    parser!(std::net::Ipv4Addr, std::net::IpAddr, std::net::SocketAddr, std::net::SocketAddrV4);
    parser!(std::num::NonZeroU8, std::num::NonZeroUsize, std::path::PathBuf);
    println!("{} {}", f64::from(dep::Half(3)), dep::Zip::from((vec![1, 2],)).0.0.count());
}
