// A generic impl's constant whose initializer names a projection of the impl's parameter: `C::Error` is of the trait
// its bound has, not of a blanket impl of another trait (equator's `CmpExpr::VTABLE`).

// The fn's body names the projection
mod instance_of_a_fn {
    use std::fmt;
    use std::ops::Deref;
    pub trait CmpError<C, L: ?Sized, R: ?Sized>: Sized {
        type Error;
    }
    pub trait Cmp<L: ?Sized, R: ?Sized>: CmpError<Self, L, R> {
        fn test(&self, l: &L, r: &R) -> Result<(), Self::Error>;
    }
    #[derive(Debug)]
    pub struct Le;
    #[derive(Debug)]
    pub struct LeError;
    #[derive(Debug)]
    pub struct Eq;
    #[derive(Debug)]
    pub struct EqError;
    impl<L: ?Sized, R: ?Sized> CmpError<Le, L, R> for Le {
        type Error = LeError;
    }
    impl<L: ?Sized, R: ?Sized> CmpError<Eq, L, R> for Eq {
        type Error = EqError;
    }
    impl<R: ?Sized, L: ?Sized + PartialOrd<R>> Cmp<L, R> for Le {
        fn test(&self, l: &L, r: &R) -> Result<(), LeError> {
            if *l <= *r { Ok(()) } else { Err(LeError) }
        }
    }
    impl<R: ?Sized, L: ?Sized + PartialEq<R>> Cmp<L, R> for Eq {
        fn test(&self, l: &L, r: &R) -> Result<(), EqError> {
            if *l == *r { Ok(()) } else { Err(EqError) }
        }
    }
    pub trait Other {
        type Error: Default;
        fn other(&self) -> Self::Error {
            Default::default()
        }
    }
    impl<T> Other for T {
        type Error = u8;
    }
    pub struct W<T>(pub T);
    impl<T> Deref for W<T> {
        type Target = T;
        fn deref(&self) -> &T {
            &self.0
        }
    }
    struct V {
        f: unsafe fn(*mut (), *const (), *const (), *const ()),
    }
    trait Info {
        const VT: &'static V;
    }
    unsafe fn as_cmp<A: Deref, B: Deref, C: Cmp<<A::Target as Deref>::Target, <B::Target as Deref>::Target>>(
        out: *mut (),
        cmp: *const (),
        l: *const (),
        r: *const (),
    ) where
        A::Target: Deref,
        B::Target: Deref,
    {
        let out = out as *mut Result<(), C::Error>;
        let cmp = &*(cmp as *const C);
        let l = &*(l as *const A);
        let r = &*(r as *const B);
        out.write(cmp.test(&**l, &**r));
    }
    struct E<C, L, R>(C, L, R);
    impl<
        A: Deref,
        B: Deref,
        C: Cmp<<<A::Target as Deref>::Target as Deref>::Target, <<B::Target as Deref>::Target as Deref>::Target>,
    > Info for E<C, &A, &B>
    where
        A::Target: Deref + Sized,
        B::Target: Deref + Sized,
        <A::Target as Deref>::Target: Deref,
        <B::Target as Deref>::Target: Deref,
        C::Error: fmt::Debug,
    {
        const VT: &'static V = &V {
            f: as_cmp::<A::Target, B::Target, C>,
        };
    }
    fn run<T: Info>(_: &T, out: *mut (), a: *const (), b: *const ()) {
        unsafe { (T::VT.f)(out, &Le as *const Le as *const (), a, b) }
    }
    pub fn main() {
        println!("{}", 1i8.other());
        let a = W(W(W(3usize)));
        let b = W(W(W(2usize)));
        let mut out: Result<(), LeError> = Ok(());
        run(
            &E(Le, &a, &b),
            &mut out as *mut _ as *mut (),
            &a.0 as *const _ as *const (),
            &b.0 as *const _ as *const (),
        );
        println!("{out:?}");
    }
}

// The initializer itself names it
mod argument_of_a_fn {
    use std::fmt;
    use std::ops::Deref;
    pub trait CmpError<C, L: ?Sized, R: ?Sized>: Sized {
        type Error;
    }
    pub trait Cmp<L: ?Sized, R: ?Sized>: CmpError<Self, L, R> {
        fn test(&self, l: &L, r: &R) -> Result<(), Self::Error>;
    }
    #[derive(Debug)]
    pub struct Le;
    #[derive(Debug)]
    pub struct LeError;
    #[derive(Debug)]
    pub struct Eq;
    #[derive(Debug)]
    pub struct EqError;
    impl<L: ?Sized, R: ?Sized> CmpError<Le, L, R> for Le {
        type Error = LeError;
    }
    impl<L: ?Sized, R: ?Sized> CmpError<Eq, L, R> for Eq {
        type Error = EqError;
    }
    impl<R: ?Sized, L: ?Sized + PartialOrd<R>> Cmp<L, R> for Le {
        fn test(&self, l: &L, r: &R) -> Result<(), LeError> {
            if *l <= *r { Ok(()) } else { Err(LeError) }
        }
    }
    impl<R: ?Sized, L: ?Sized + PartialEq<R>> Cmp<L, R> for Eq {
        fn test(&self, l: &L, r: &R) -> Result<(), EqError> {
            if *l == *r { Ok(()) } else { Err(EqError) }
        }
    }
    pub trait Other {
        type Error: Default;
        fn other(&self) -> Self::Error {
            Default::default()
        }
    }
    impl<T> Other for T {
        type Error = u8;
    }
    pub struct W<T>(pub T);
    impl<T> Deref for W<T> {
        type Target = T;
        fn deref(&self) -> &T {
            &self.0
        }
    }
    pub struct Wr<T>(pub T);
    struct V {
        d: fn() -> String,
    }
    trait Info {
        const VT: &'static V;
    }
    fn dbg<C: fmt::Debug, E: Default + fmt::Debug>() -> String {
        format!("{:?}", E::default())
    }
    impl Default for LeError {
        fn default() -> LeError {
            LeError
        }
    }
    struct E<C, L, R>(C, L, R);
    impl<
        A: Deref,
        B: Deref,
        C: fmt::Debug
            + Cmp<<<A::Target as Deref>::Target as Deref>::Target, <<B::Target as Deref>::Target as Deref>::Target>,
    > Info for E<C, &A, &B>
    where
        A::Target: Deref + Sized,
        B::Target: Deref + Sized,
        <A::Target as Deref>::Target: Deref,
        <B::Target as Deref>::Target: Deref,
        C::Error: fmt::Debug + Default,
    {
        const VT: &'static V = &V { d: dbg::<C, C::Error> };
    }
    fn run<T: Info>(_: &T) -> String {
        (T::VT.d)()
    }
    pub fn main() {
        println!("{}", 1i8.other());
        let a = W(W(W(3usize)));
        let b = W(W(W(2usize)));
        println!("{}", run(&E(Le, &a, &b)));
    }
}

fn main() {
    instance_of_a_fn::main();
    argument_of_a_fn::main();
}
