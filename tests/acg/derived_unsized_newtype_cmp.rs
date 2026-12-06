mod bytes {
    use std::cmp::Ordering;

    #[repr(transparent)]
    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    pub struct Bytes([u8]);

    impl Bytes {
        pub fn of(bytes: &[u8]) -> &Self {
            unsafe { &*(bytes as *const [u8] as *const Self) }
        }
    }

    impl PartialEq<str> for Bytes {
        fn eq(&self, other: &str) -> bool {
            self.eq(Self::of(other.as_bytes()))
        }
    }

    impl PartialOrd<str> for Bytes {
        fn partial_cmp(&self, other: &str) -> Option<Ordering> {
            self.partial_cmp(Self::of(other.as_bytes()))
        }
    }
}

fn main() {
    let v = bytes::Bytes::of(b"abc");
    let longer = bytes::Bytes::of(b"abcd");
    let equal = bytes::Bytes::of(b"abc");
    println!("{} {:?}", v.eq("abc"), v.partial_cmp("abd"));
    println!("{} {} {:?}", v.eq(equal), v.ne(longer), longer.cmp(v));
}
