// Conversions whose target only the context gives, as rav1e, ravif, exr and anyhow write them.

// ravif: match arms convert a tuple and an array, the closure's result is the bound's item
mod arms_of_different_tuples {
    #[derive(Clone, Copy)]
    enum M {
        A,
        B,
    }
    fn enc(p: impl IntoIterator<Item = [u8; 3]> + Send) -> u32 {
        p.into_iter().map(|a| a[0] as u32 + a[2] as u32).sum()
    }
    fn t(x: u8) -> (u8, u8, u8) {
        (x, x, x + 1)
    }
    fn u(x: u8) -> [u8; 3] {
        [x; 3]
    }
    fn go(m: M, v: &[u8]) -> u32 {
        let p = v.iter().map(|&x| match m {
            M::A => t(x).into(),
            M::B => u(x).into(),
        });
        enc(p)
    }
    pub fn main() {
        println!("{} {}", go(M::A, &[1, 2]), go(M::B, &[3]));
    }
}

// A tuple of three into the annotated array
mod tuple_to_array {
    pub fn main() {
        let a: [u8; 3] = (1u8, 2, 3).into();
        println!("{:?}", a);
    }
}

// A tuple given to impl Into<[u16; 2]>, and both ways between tuples and arrays
mod impl_into_array {
    fn g(a: impl Into<[u16; 2]>) -> u16 {
        a.into()[1]
    }
    pub fn main() {
        println!("{}", g((1, 2)));
        let (x, y): (String, String) = ["a".to_string(), "b".to_string()].into();
        println!("{x}{y}");
        let z: [String; 2] = (x, y).into();
        println!("{:?}", z);
    }
}

// An array into the let pattern's tuple
mod array_to_tuple {
    pub fn main() {
        let v = [5u8, 6];
        let (a, b): (u8, u8) = v.into();
        println!("{a} {b}");
    }
}

// ravif: the closure's into is typed by a later call's bound
mod closure_result {
    struct Enc;
    fn f(x: u8) -> (u8, u8, u8) {
        (x, x + 1, x + 2)
    }
    impl Enc {
        fn go(&self, planes: impl IntoIterator<Item = [u8; 3]> + Send) -> usize {
            planes.into_iter().map(|p| p[1] as usize).sum::<usize>()
        }
        fn enc(&self, buf: &[u8]) -> usize {
            let planes = buf.iter().map(|px| f(*px).into());
            self.go(planes)
        }
    }
    pub fn main() {
        println!("{}", Enc.enc(&[1, 2]));
    }
}

// bitstream-io: a count given as impl TryInto<SignedBitCount<BITS>>
mod try_into_impl_argument {
    #[derive(Debug, Clone, Copy)]
    pub struct BitCount<const MAX: u32> {
        bits: u32,
    }
    impl BitCount<{ u32::MAX }> {
        pub const fn unknown(bits: u32) -> Self {
            Self { bits }
        }
    }
    impl<const MAX: u32> BitCount<MAX> {
        fn get(self) -> u32 {
            self.bits
        }
    }
    #[derive(Debug)]
    pub struct SignedBitCount<const MAX: u32> {
        bits: BitCount<MAX>,
        unsigned: u32,
    }
    impl<const MAX: u32> TryFrom<BitCount<MAX>> for SignedBitCount<MAX> {
        type Error = ();
        fn try_from(c: BitCount<MAX>) -> Result<Self, ()> {
            if c.bits > 0 {
                Ok(Self {
                    bits: c,
                    unsigned: c.bits - 1,
                })
            } else {
                Err(())
            }
        }
    }
    pub trait W {
        fn counted<const BITS: u32, S: Copy + Into<i64>>(
            &mut self,
            bits: impl TryInto<SignedBitCount<BITS>>,
            v: S,
        ) -> Result<i64, String>;
        fn var<S: Copy + Into<i64>>(&mut self, bits: u32, v: S) -> Result<i64, String> {
            self.counted(BitCount::unknown(bits), v)
        }
    }
    struct B(i64);
    impl W for B {
        fn counted<const BITS: u32, S: Copy + Into<i64>>(
            &mut self,
            bits: impl TryInto<SignedBitCount<BITS>>,
            v: S,
        ) -> Result<i64, String> {
            let c = bits.try_into().map_err(|_| "neg".to_string())?;
            self.0 += v.into() * c.bits.get() as i64 + c.unsigned as i64;
            Ok(self.0)
        }
    }
    pub fn main() {
        let mut b = B(0);
        println!("{:?} {:?} {:?}", b.var(4, 7i32), b.var(0, 1i8), b.var(2, -5i64));
    }
}

// rav1e: `as_` in the tuple arms of an if is typed by the call the names are passed to
mod tuple_of_as {
    trait As<T> {
        fn as_(self) -> T;
    }
    impl As<char> for u8 {
        fn as_(self) -> char {
            self as char
        }
    }
    impl As<i32> for u8 {
        fn as_(self) -> i32 {
            self as i32
        }
    }
    fn n2(p1: i32, p0: i32) -> i32 {
        p1 + p0
    }
    pub fn main() {
        let r = [1u8, 2];
        let h = r.len() > 1;
        let (p1, p0) = if h {
            (r[0].as_(), r[1].as_())
        } else {
            (r[1].as_(), r[0].as_())
        };
        let nn = n2(p1, p0);
        println!("{}", nn);
    }
}

fn main() {
    arms_of_different_tuples::main();
    tuple_to_array::main();
    impl_into_array::main();
    array_to_tuple::main();
    closure_result::main();
    try_into_impl_argument::main();
    tuple_of_as::main();
}
