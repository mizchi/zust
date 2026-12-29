// Shapes from image's dependencies: float constants, a counted extend, results behind `impl Trait`, a block import of a
// braced struct with type arguments, and `<&I as Deref>::Target` beside a trait's own `Target`.

// moxcms: products and quotients of unsuffixed floats
mod float_constants {
    const PQ_M1: f32 = 2610. / 16384.;
    const PQ_M2: f32 = 128. * 2523. / 4096.;
    const PQ_C1: f32 = 3424. / 4096.;
    const PQ_C2: f32 = 32. * 2413. / 4096.;
    const PQ_C3: f32 = 32. * 2392. / 4096.;
    fn to(x: f32) -> f32 {
        let p = x.powf(1. / PQ_M2);
        (0_f32.max(p - PQ_C1) / (PQ_C2 - PQ_C3 * p)).powf(1. / PQ_M1)
    }
    fn from(x: f32) -> f32 {
        let p = x.powf(PQ_M1);
        ((PQ_C1 + PQ_C2 * p) / (1. + PQ_C3 * p)).powf(PQ_M2)
    }
    pub fn main() {
        println!("{} {}", to(0.5), from(0.5));
    }
}

// The same within an array
mod float_in_an_array {
    const M: [f32; 1] = [1.0 * 2.0 / 4.0];
    pub fn main() {
        println!("{:?}", M);
    }
}

// arrayvec: the closure field's parameters come from the struct's bound
mod guard_with_a_closure_field {
    struct Guard<T, D, F: FnMut(&D, &mut T)> {
        value: T,
        data: D,
        f: F,
    }
    impl<T, D, F: FnMut(&D, &mut T)> Drop for Guard<T, D, F> {
        fn drop(&mut self) {
            (self.f)(&self.data, &mut self.value)
        }
    }
    type LenUint = u32;
    struct V<T, const N: usize> {
        len: LenUint,
        xs: [Option<T>; N],
    }
    impl<T, const N: usize> V<T, N> {
        fn len(&self) -> usize {
            self.len as usize
        }
        fn ext<I, const CHECK: bool>(&mut self, it: I)
        where
            I: IntoIterator<Item = T>,
        {
            let len = self.len();
            let mut guard = Guard {
                value: &mut self.len,
                data: len,
                f: move |&len, self_len| {
                    **self_len = len as LenUint;
                },
            };
            for x in it {
                if CHECK && guard.data == N {
                    panic!("full")
                }
                self.xs[guard.data] = Some(x);
                guard.data += 1;
            }
        }
    }
    pub fn main() {
        let mut v: V<String, 3> = V {
            len: 0,
            xs: [None, None, None],
        };
        v.ext::<_, true>(vec!["a".to_string(), "b".to_string()]);
        println!("{} {:?}", v.len, v.xs);
    }
}

// Readers and writers returned as impl Trait
mod opaque_readers {
    use std::io::{self, Cursor, Read, Write};
    pub trait RExt: io::Read {
        fn u8x(&mut self) -> io::Result<u8> {
            let mut b = [0; 1];
            self.read_exact(&mut b)?;
            Ok(b[0])
        }
    }
    impl<R: io::Read + ?Sized> RExt for R {}
    pub trait WExt: io::Write {
        fn w16(&mut self, n: u16) -> io::Result<()> {
            self.write_all(&n.to_be_bytes())
        }
    }
    impl<W: io::Write + ?Sized> WExt for W {}
    fn mk<'a, T: Read + 'a>(t: &'a mut T) -> impl Read + 'a {
        t.take(1)
    }
    fn mw<'a, T: Write + 'a>(t: &'a mut T) -> impl Write + 'a {
        t
    }
    pub trait Other {
        fn u8x(&self) -> u8;
    }
    struct Dec<R> {
        reader: R,
        n: usize,
    }
    fn rows<F: FnMut(&mut [u8]) -> io::Result<()>>(buf: &mut [u8], n: usize, mut f: F) -> io::Result<()> {
        for r in buf.chunks_mut(n) {
            f(r)?;
        }
        Ok(())
    }
    impl<R: Read> Dec<R> {
        fn reader(&mut self) -> &mut R {
            &mut self.reader
        }
        fn go(&mut self, buf: &mut [u8]) -> io::Result<()> {
            let reader = &mut self.reader;
            let n = self.n;
            rows(buf, n, |row| {
                for p in row.iter_mut() {
                    *p = reader.u8x()?;
                }
                Ok(())
            })
        }
    }
    enum In<R: Read> {
        A(Box<Dec<R>>),
        B(u8),
    }
    struct Ico<R: Read> {
        inner: In<R>,
    }
    impl<R: Read> Ico<R> {
        fn go(self) -> io::Result<u8> {
            match self.inner {
                In::A(mut decoder) => {
                    let r = decoder.reader();
                    let mut t = 0;
                    for _ in 0..2 {
                        for _ in 0..1 {
                            let m = r.u8x()?;
                            t += m;
                        }
                    }
                    Ok(t)
                }
                In::B(x) => Ok(x),
            }
        }
    }
    fn enc(writer: &mut dyn Write, samples: &[u16]) -> io::Result<()> {
        samples
            .iter()
            .try_for_each(|&s| writer.w16(s).map_err(io::Error::other))
    }
    pub fn main() {
        let d = [1u8, 2, 3, 4, 5, 6, 7];
        let mut b = [0u8; 4];
        let mut dec = Dec {
            reader: Cursor::new(&d[..]),
            n: 2,
        };
        dec.go(&mut b).unwrap();
        println!("{:?}", b);
        println!(
            "{}",
            Ico {
                inner: In::A(Box::new(dec))
            }
            .go()
            .unwrap()
        );
        println!("{}", Ico::<Cursor<&[u8]>> { inner: In::B(3) }.go().unwrap());
        let mut o: Vec<u8> = vec![];
        enc(&mut o, &[1, 2]).unwrap();
        println!("{:?}", o);
        let mut c = Cursor::new(&d[..]);
        println!("{}", mk(&mut c).u8x().unwrap());
        mw(&mut o).w16(7).unwrap();
        println!("{:?}", o);
    }
}

// nom: a parser of a fn pointer parameter behind impl Parser
mod opaque_parser {
    pub trait Parser<I> {
        type Output;
        type Error;
        fn parse(&mut self, input: I) -> Result<(I, Self::Output), Self::Error>;
    }
    impl<I, O, E, F: FnMut(I) -> Result<(I, O), E>> Parser<I> for F {
        type Output = O;
        type Error = E;
        fn parse(&mut self, i: I) -> Result<(I, O), E> {
            self(i)
        }
    }
    struct Pre<F, G>(F, G);
    impl<I, E, F: Parser<I, Error = E>, G: Parser<I, Error = E>> Parser<I> for Pre<F, G> {
        type Output = <G as Parser<I>>::Output;
        type Error = E;
        fn parse(&mut self, i: I) -> Result<(I, Self::Output), E> {
            let (i, _) = self.0.parse(i)?;
            self.1.parse(i)
        }
    }
    fn pre<I, O, E, F, G>(f: F, g: G) -> impl Parser<I, Output = O, Error = E>
    where
        F: Parser<I, Error = E>,
        G: Parser<I, Output = O, Error = E>,
    {
        Pre(f, g)
    }
    fn dg(i: &str) -> Result<(&str, u8), String> {
        let n = i.bytes().next().ok_or("end".to_string())?;
        Ok((&i[1..], n - b'0'))
    }
    fn an<T: Copy, E>(i: T) -> Result<(T, u8), E> {
        Ok((i, 7))
    }
    fn tag<T: Copy, E>(n: u8) -> impl Fn(T) -> Result<(T, u8), E> {
        move |i| Ok((i, n))
    }
    fn dn(i: i64) -> Result<(i64, u8), String> {
        Ok((i / 10, (i % 10) as u8))
    }
    fn go(f: fn(i64) -> Result<(i64, u8), String>) -> impl Parser<i64, Output = u8, Error = String> {
        pre(an, f)
    }
    pub fn main() {
        println!("{:?}", go(dn).parse(123));
    }
}

// rav1e: `AV::<_>::new()` with AV imported in the fn
mod block_import {
    mod arr {
        mod inner {
            pub struct AV<T> {
                xs: Vec<T>,
            }
            impl<T> AV<T> {
                pub fn new() -> Self {
                    AV { xs: vec![] }
                }
                pub fn push(&mut self, t: T) {
                    self.xs.push(t)
                }
                pub fn len(&self) -> usize {
                    self.xs.len()
                }
            }
        }
        pub use inner::AV;
    }
    fn c(n: usize) -> usize {
        use arr::AV;
        let mut d = AV::<_>::new();
        d.push(n as u8);
        d.len()
    }
    fn e(n: usize) -> usize {
        use arr::AV as Q;
        let mut d = Q::<u8>::new();
        d.push(n as u8);
        d.len()
    }
    pub fn main() {
        println!("{:?} {}", c(2), e(3));
    }
}

// image: the pixel type through `<&I as Deref>::Target`
mod deref_target_of_a_reference {
    use std::ops::Deref;
    mod ptr {
        pub trait CastTo {
            type Target;
        }
        impl<T> CastTo for T {
            type Target = T;
        }
    }
    trait View {
        type Px: Default + std::fmt::Debug;
        fn px(&self) -> Self::Px;
    }
    struct Buf<P>(P);
    impl<P: Copy + Default + std::fmt::Debug> View for Buf<P> {
        type Px = P;
        fn px(&self) -> P {
            self.0
        }
    }
    struct Sub<I>(I);
    type Px<I> = <<I as Deref>::Target as View>::Px;
    impl<I> Sub<I> {
        fn first(&self) -> Vec<Px<I>>
        where
            I: Deref,
            I::Target: View,
        {
            let b = &*self.0;
            let mut v = Vec::new();
            v.push(b.px());
            v
        }
    }
    fn crop<I: View>(i: &I) -> Sub<&I> {
        Sub(i)
    }
    pub fn main() {
        let a = Buf(3u8);
        let b = Buf(4u16);
        let x: Vec<u8> = crop(&a).first();
        let y: Vec<u16> = crop(&b).first();
        println!("{x:?} {y:?}");
    }
}

fn main() {
    float_constants::main();
    float_in_an_array::main();
    guard_with_a_closure_field::main();
    opaque_readers::main();
    opaque_parser::main();
    block_import::main();
    deref_target_of_a_reference::main();
}
