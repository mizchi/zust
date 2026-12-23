// A trait implemented for both `&X` and `&mut X`: a method called on `self` in either impl's body, or in the trait's
// default, is the impl's whose self the receiver is; a default method that one of the impls overrides is the other's
// default there; and a default `&mut self` method of an impl for a reference or a number takes the local's address

mod both {
    pub trait Foo: Sized {
        fn bar(&self) -> u32;
        fn baz(&self) -> u32 { self.req() + 100 }
        fn req(&self) -> u32;
    }
    pub struct BarTy { pub x: u32 }
    impl<'a> Foo for &'a BarTy {
        fn bar(&self) -> u32 { self.baz() * 10 + self.x }
        fn req(&self) -> u32 { 1 }
    }
    impl<'a> Foo for &'a mut BarTy {
        fn bar(&self) -> u32 { self.baz() * 10 + self.x }
        fn req(&self) -> u32 { 2 }
    }
}

mod overridden {
    pub trait Named: Sized {
        fn name(self) -> &'static str { "default" }
        fn kind(&self) -> u8;
    }
    pub struct S;
    impl<'a> Named for &'a S { fn kind(&self) -> u8 { 1 } }
    impl<'a> Named for &'a mut S { fn kind(&self) -> u8 { 2 } fn name(self) -> &'static str { "mut" } }
    pub struct T;
    impl<'a> Named for &'a T { fn kind(&self) -> u8 { 3 } fn name(self) -> &'static str { "shared" } }
    impl<'a> Named for &'a mut T { fn kind(&self) -> u8 { 4 } }
}

mod bump {
    pub trait Bump: Sized {
        fn bump(&mut self) -> u32 { self.get() + 1 }
        fn get(&self) -> u32;
    }
    pub struct S(pub u32);
    impl<'a> Bump for &'a S { fn get(&self) -> u32 { self.0 } }
    impl<'a> Bump for &'a mut S { fn get(&self) -> u32 { self.0 * 2 } }
    impl Bump for u32 { fn get(&self) -> u32 { *self } }
}

mod pointers {
    pub trait Foo: Sized {
        fn baz(&self) -> u32 { 9 }
    }
    pub struct BarTy;
    impl Foo for *const BarTy {}
    impl<'a> Foo for &'a BarTy {}
    impl<'a> Foo for &'a mut BarTy {}
    impl Foo for Box<BarTy> {}
}

fn main() {
    use both::Foo as _;
    let mut b = both::BarTy { x: 7 };
    println!("{} {}", (&b).bar(), (&mut b).bar());
    let r = &b;
    println!("{}", r.baz());
    let m = &mut b;
    println!("{}", m.baz());

    use overridden::Named;
    let mut s = overridden::S;
    let a = &s;
    println!("{} {} {}", a.name(), a.kind(), <&overridden::S as Named>::name(a));
    let c = &mut s;
    println!("{} {}", c.kind(), c.name());
    let mut t = overridden::T;
    println!("{} {}", (&t).name(), (&mut t).name());

    use bump::Bump;
    let mut s = bump::S(5);
    let mut a = &s;
    println!("{}", a.bump());
    let mut c = &mut s;
    println!("{}", c.bump());
    let mut x = 5u32;
    println!("{}", x.bump());

    use pointers::Foo as _;
    let mut b = pointers::BarTy;
    let p: *const pointers::BarTy = &b;
    println!("{} {} {} {}", p.baz(), (&b).baz(), (&mut b).baz(), Box::new(pointers::BarTy).baz());
}
