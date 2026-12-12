// Impls of a trait for a type and for a reference to it: which one a call takes, as rustc's method probe and path
// calls pick it. A dot call takes the by-value step first, then the autoref; a path call `Tr::f(&x)` has the
// argument's type, less the `&` of a `&self` method, for Self; a generic `t.f()` is the bound's method for T. The
// self type may be a scalar, a struct, or a trait object. An integer literal takes its type from the one impl that
// fits, through an impl for a reference or the bound of a blanket impl's parameter. An impl for a reference that
// leaves a default method out has the trait's default for it, with the reference for Self.

mod scalar {
    pub trait Tr { fn f(&self) -> u8 { 1 } }
    impl Tr for u8 { fn f(&self) -> u8 { 2 } }
    impl<'a> Tr for &'a u8 { fn f(&self) -> u8 { 3 } }
    fn g<T: Tr>(t: T) -> u8 { t.f() }

    pub fn run() {
        let x: &u8 = &0u8;
        println!("scalar: {} {} {} {} {}", x.f(), g(x), (&x).f(), (*x).f(), g(*x));
        println!("scalar paths: {} {} {} {}", Tr::f(x), Tr::f(&x), <&u8 as Tr>::f(&x), <u8 as Tr>::f(x));
    }
}

mod structs {
    pub trait Tr { fn f(&self) -> u8 { 1 } }
    pub struct S;
    impl S { fn f(&self) -> u8 { 9 } }
    impl Tr for S { fn f(&self) -> u8 { 2 } }
    impl<'a> Tr for &'a S { fn f(&self) -> u8 { 3 } }
    fn g<T: Tr>(t: T) -> u8 { t.f() }

    pub fn run() {
        let x: &S = &S;
        println!("struct: {} {} {} {}", x.f(), g(x), g(S), (&x).f());
        println!("struct paths: {} {} {} {}", Tr::f(x), Tr::f(&x), <&S as Tr>::f(&x), <S as Tr>::f(x));
    }
}

mod objects {
    pub trait Tr { fn f(&self) -> u8 { 1 } fn h(self) -> u8 where Self: Sized { 7 } }
    impl Tr for u8 { fn f(&self) -> u8 { 2 } }
    impl<'a> Tr for &'a (dyn Tr + 'a) { fn f(&self) -> u8 { 3 } fn h(self) -> u8 { 8 } }
    fn g<T: Tr>(t: T) -> u8 { t.f() }
    pub trait W { fn w(&mut self) -> u8; }
    impl W for u16 { fn w(&mut self) -> u8 { *self += 1; 4 } }
    impl<'a> W for &'a mut (dyn W + 'a) { fn w(&mut self) -> u8 { (**self).w() + 10 } }
    fn h<T: W>(mut t: T) -> u8 { t.w() }

    pub fn run() {
        let x: &dyn Tr = &0u8;
        println!("dyn: {} {} {} {} {}", x.f(), g(x), (&x).f(), Tr::f(&x), x.h());
        let mut v = 0u16;
        let y: &mut dyn W = &mut v;
        println!("dyn mut: {}", h(y));
        let mut y: &mut dyn W = &mut v;
        println!("dyn mut: {} {}", (&mut y).w(), W::w(&mut y));
        println!("dyn mut: {v}");
    }
}

mod defaults {
    pub trait Tr { fn f(&self) -> u8 { 1 } fn h(self) -> u8 where Self: Sized { 7 } }
    impl Tr for u8 { fn f(&self) -> u8 { 2 } }
    impl<'a> Tr for &'a u8 {}
    pub struct S;
    impl S { fn f(&self) -> u8 { 9 } }
    impl Tr for S { fn f(&self) -> u8 { 2 } }
    impl<'a> Tr for &'a S {}
    fn g<T: Tr>(t: T) -> u8 { t.f() }

    pub fn run() {
        let x: &u8 = &0u8;
        println!("defaults: {} {} {} {} {} {}", x.f(), (&x).f(), g(x), Tr::f(&x), Tr::f(x), x.h());
        println!("defaults: {} {} {}", <&u8 as Tr>::f(&x), Tr::h(x), (&&x).f());
        let s: &S = &S;
        println!("defaults: {} {} {} {} {} {}", s.f(), (&s).f(), g(s), Tr::f(&s), Tr::f(s), s.h());
        println!("defaults: {} {} {}", <&S as Tr>::f(&s), Tr::h(s), (&&s).f());
    }
}

mod object_defaults {
    pub trait Tr { fn f(&self) -> u8 { 1 } fn h(self) -> u8 where Self: Sized { 7 } }
    impl Tr for u8 { fn f(&self) -> u8 { 2 } }
    impl<'a> Tr for &'a (dyn Tr + 'a) {}
    fn g<T: Tr>(t: T) -> u8 { t.f() }
    pub trait Up { fn f(&self) -> u8 { 1 } }
    impl Up for u8 { fn f(&self) -> u8 { 2 } }
    impl<'a> Up for &'a (dyn Up + 'a) { fn f(&self) -> u8 { 3 } }

    pub fn run() {
        let x: &dyn Tr = &0u8;
        println!("object defaults: {} {} {} {} {}", x.f(), (&x).f(), g(x), Tr::f(&x), x.h());
        println!("object defaults: {} {} {}", Tr::h(x), <&dyn Tr as Tr>::f(&x), (&&x).f());
        println!("object paths: {} {} {}", <dyn Tr as Tr>::f(x), <dyn Tr>::f(x), Tr::f(x));
        let y: &dyn Up = &0u8;
        println!("object probe: {} {} {} {}", y.f(), (&y).f(), (&&y).f(), (&&&y).f());
    }
}

mod literals {
    pub trait Speak { fn say(&self) -> u8; fn hi(&self) -> u8 { self.say() } }
    impl Speak for isize { fn say(&self) -> u8 { std::mem::size_of_val(self) as u8 } }
    impl<T: Speak> Speak for Option<T> {
        fn say(&self) -> u8 {
            match self {
                Some(x) => 10 + x.say(),
                None => 0,
            }
        }
    }
    pub trait Get { fn get(self) -> u8; }
    impl<'a> Get for &'a isize { fn get(self) -> u8 { std::mem::size_of_val(self) as u8 } }

    pub fn run() {
        println!("literals: {} {} {} {}", 3.hi(), Some(3).hi(), Some(Some(3)).hi(), None::<isize>.hi());
        let x = Some(6);
        println!("literals: {} {}", x.hi(), x.say());
        let y = 6;
        println!("literals: {} {}", (&6).get(), (&y).get());
    }
}

mod boxes {
    pub trait Fetch { fn fetch(self) -> isize; }
    impl<'a> Fetch for &'a isize { fn fetch(self) -> isize { *self } }
    pub struct W(pub isize);
    impl std::ops::Deref for W {
        type Target = isize;
        fn deref(&self) -> &isize { &self.0 }
    }

    pub fn run() {
        let x: Box<isize> = Box::new(6);
        let r = &x;
        let b = Box::new(Box::new(7isize));
        println!("boxes: {} {} {} {} {}", x.fetch(), (&x).fetch(), r.fetch(), b.fetch(), W(8).fetch());
        let x: Box<_> = 6.into();
        println!("boxes: {}", x.fetch());
    }
}

fn main() {
    scalar::run();
    structs::run();
    objects::run();
    defaults::run();
    object_defaults::run();
    literals::run();
    boxes::run();
}
