// A method on a value of a type parameter is the bound's trait's, also when the parameter is a reference and
// another trait has a blanket impl with a method of the same name.
mod q {
    pub trait Frag {
        fn span(&self) -> Option<u32> {
            None
        }
        fn weight(&self) -> u32 {
            1
        }
        fn take(self) -> u32
        where
            Self: Sized,
        {
            100
        }
    }
    impl<T: Frag + ?Sized> Frag for &T {
        fn span(&self) -> Option<u32> {
            <T as Frag>::span(*self).map(|n| n + 1)
        }
        fn take(self) -> u32 {
            200 + (*self).weight()
        }
    }
    impl<T: Frag + ?Sized> Frag for &mut T {
        fn span(&self) -> Option<u32> {
            <T as Frag>::span(*self).map(|n| n + 10)
        }
    }
    impl Frag for u32 {
        fn span(&self) -> Option<u32> {
            Some(*self)
        }
        fn weight(&self) -> u32 {
            *self * 2
        }
    }
    impl Frag for str {
        fn span(&self) -> Option<u32> {
            Some(self.len() as u32)
        }
    }
    impl Frag for String {
        fn span(&self) -> Option<u32> {
            Some(self.len() as u32 + 40)
        }
    }
    // (impls that leave every method to the trait's defaults)
    impl Frag for u8 {}
    impl Frag for char {}
    impl Frag for bool {}
    impl Frag for f64 {}
    impl Frag for () {}
    impl Frag for [u8] {}
    pub struct Q;
    impl Frag for Q {}
    pub struct P(pub u32);
    impl Frag for P {
        fn span(&self) -> Option<u32> {
            Some(self.0 + 1000)
        }
    }
    pub fn f<T: Frag>(x: T) -> Option<u32> {
        x.span()
    }
    pub fn by_ref<T: Frag>(x: &T) -> Option<u32> {
        x.span()
    }
    pub fn weight<T: Frag>(x: T) -> u32 {
        x.weight()
    }
    pub fn take<T: Frag>(x: T) -> u32 {
        x.take()
    }
    pub fn first<T: Frag>(xs: &[T]) -> Option<u32> {
        xs[0].span()
    }
    pub fn second<T: Frag>(xs: [T; 2]) -> (Option<u32>, u32) {
        (xs[1].span(), (&xs[1]).weight())
    }
    pub struct Adapter<T: Frag>(pub T);
    impl<T: Frag> Adapter<T> {
        pub fn span(&self) -> Option<u32> {
            self.0.span()
        }
        pub fn both(&self) -> (Option<u32>, u32) {
            let inner = &self.0;
            (inner.span(), inner.weight())
        }
    }
}
mod s {
    pub trait Spanned {
        fn span(&self) -> u32;
        fn weight(&self) -> u32;
        fn take(self) -> u32
        where
            Self: Sized;
    }
    impl<T: ?Sized + std::fmt::Display> Spanned for T {
        fn span(&self) -> u32 {
            7
        }
        fn weight(&self) -> u32 {
            8
        }
        fn take(self) -> u32
        where
            Self: Sized,
        {
            9
        }
    }
}

trait WriteByte {
    fn append(&mut self, byte: u8) { self.write_byte(byte); }
    fn write_byte(&mut self, byte: u8);
}

impl WriteByte for &mut [u8] {
    fn write_byte(&mut self, byte: u8) { self[0] = byte; }
}

impl<T: WriteByte + ?Sized> WriteByte for &mut T {
    fn append(&mut self, byte: u8) { (**self).append(byte); }
    fn write_byte(&mut self, byte: u8) { (**self).write_byte(byte); }
}

fn encode<T: WriteByte>(out: &mut T, byte: u8) { out.append(byte); }

trait TakeSlice {
    fn take(self) -> usize;
}

impl<E> TakeSlice for &mut [E] {
    fn take(self) -> usize { self.len() }
}

fn consume<T: TakeSlice>(out: T) -> usize { out.take() }

fn main() {
    let n = 5u32;
    let mut m = 6u32;
    println!("{:?} {:?} {:?}", q::f(5u32), q::f(&5u32), q::f(&&5u32));
    println!("{:?} {:?}", q::f(&mut m), q::f(&n));
    println!("{:?} {:?} {:?}", q::f("abc"), q::f(&String::from("ab")), q::f(String::from("ab")));
    println!("{:?} {:?}", q::f(&q::P(1)), q::f(q::P(2)));
    println!("{:?} {:?} {:?}", q::by_ref(&5u32), q::by_ref(&&5u32), q::by_ref(&"abcd"));
    println!("{} {} {}", q::weight(5u32), q::weight(&5u32), q::weight("x"));
    println!("{} {} {}", q::take(5u32), q::take(&5u32), q::take(&&5u32));
    println!("{:?} {:?} {:?}", q::Adapter(&5u32).span(), q::Adapter(5u32).span(), q::Adapter("xy").span());
    println!("{:?} {:?}", q::Adapter(&5u32).both(), q::Adapter(&q::P(3)).both());
    println!("{:?} {:?} {:?} {:?}", q::f(5u8), q::f(&5u8), q::f(&&5u8), q::f(&mut 5u8));
    println!("{:?} {:?} {:?} {:?}", q::f(&'c'), q::f(&true), q::f(&1.5f64), q::f(&()));
    println!("{:?} {:?} {:?}", q::f(&b"ab"[..]), q::f(&q::Q), q::f(q::Q));
    println!("{} {} {} {}", q::weight(&5u8), q::take(&5u8), q::take(&'c'), q::take(&q::Q));
    println!("{:?} {:?} {:?}", q::by_ref(&5u8), q::by_ref(&&5u8), q::by_ref(&&q::Q));
    println!("{:?} {:?} {:?}", q::Adapter(&5u8).span(), q::Adapter(&5u8).both(), q::Adapter(&q::Q).both());
    println!("{:?} {:?} {:?}", q::first(&[&5u8]), q::first(&[&5u32, &6]), q::first(&[7u32]));
    println!("{:?} {:?}", q::second([&5u8, &6]), q::second([&5u32, &6]));
    let mut bytes = [0u8; 2];
    encode(&mut &mut bytes[..], 9);
    println!("{:?}", bytes);
    println!("{}", consume(&mut bytes[..]));
}
