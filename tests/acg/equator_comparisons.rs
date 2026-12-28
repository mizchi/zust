// equator's comparisons (aligned-vec's assert!): argument types that a bound of projections gives, an associated type
// of a supertrait that names Self, and the autoref choice between an impl for the reference and one for the type.

// The arguments are the targets of the other parameters, also three references deep
mod compare_targets {
    use std::ops::Deref;
    trait Cmp<L: ?Sized, R: ?Sized> {
        fn test(&self, l: &L, r: &R) -> bool;
    }
    struct Le;
    impl<R: ?Sized, L: ?Sized + PartialOrd<R>> Cmp<L, R> for Le {
        fn test(&self, l: &L, r: &R) -> bool {
            *l <= *r
        }
    }
    struct W<T>(T);
    impl<T> Deref for W<T> {
        type Target = T;
        fn deref(&self) -> &T {
            &self.0
        }
    }
    struct E<C, L, R> {
        cmp: C,
        lhs: L,
        rhs: R,
    }
    trait Expr {
        fn eval(&self) -> bool;
    }
    impl<
        A: Deref,
        B: Deref,
        C: Cmp<
                <<<A as Deref>::Target as Deref>::Target as Deref>::Target,
                <<<B as Deref>::Target as Deref>::Target as Deref>::Target,
            >,
    > Expr for E<&W<C>, &A, &B>
    where
        A::Target: Deref,
        B::Target: Deref,
        <A::Target as Deref>::Target: Deref,
        <B::Target as Deref>::Target: Deref,
    {
        fn eval(&self) -> bool {
            self.cmp.0.test(&***self.lhs, &***self.rhs)
        }
    }
    /// The bound's arguments are the targets of the other parameters
    fn one<A: Deref, B: Deref, C: Cmp<A::Target, B::Target>>(c: &C, a: &A, b: &B) -> bool {
        c.test(a, b)
    }
    pub fn main() {
        println!(
            "{} {}",
            one(&Le, &W(1usize), &W(2usize)),
            one(&Le, &W(3usize), &W(2usize))
        );
        let e = E {
            cmp: &W(Le),
            lhs: &W(W(W(1usize))),
            rhs: &W(W(W(2usize))),
        };
        println!("{}", e.eval());
    }
}

// The same where another trait of the program has a `test` too
mod beside_another_test {
    use std::ops::Deref;
    pub mod o {
        pub struct Le;
        pub trait Cmp<L: ?Sized, R: ?Sized> {
            fn test(&self, l: &L, r: &R) -> bool;
        }
        impl<R: ?Sized, L: ?Sized + PartialOrd<R>> Cmp<L, R> for Le {
            fn test(&self, l: &L, r: &R) -> bool {
                *l <= *r
            }
        }
        pub fn f() -> u8 {
            Le.test(&3, &4) as u8
        }
    }

    trait Cmp<L: ?Sized, R: ?Sized> {
        fn test(&self, l: &L, r: &R) -> bool;
    }
    struct Le;
    impl<R: ?Sized, L: ?Sized + PartialOrd<R>> Cmp<L, R> for Le {
        fn test(&self, l: &L, r: &R) -> bool {
            *l <= *r
        }
    }
    struct W<T>(T);
    impl<T> Deref for W<T> {
        type Target = T;
        fn deref(&self) -> &T {
            &self.0
        }
    }
    fn one<A: Deref, B: Deref, C: Cmp<A::Target, B::Target>>(c: &C, a: &A, b: &B) -> bool {
        c.test(a, b)
    }
    pub fn main() {
        println!("{}", o::f());
        println!(
            "{} {}",
            one(&Le, &W(1usize), &W(2usize)),
            one(&Le, &W(3usize), &W(2usize))
        );
    }
}

// The vtable of what has one, () for the rest
mod vtable_by_reference {
    use std::fmt::Debug;
    use std::ops::Deref;
    trait CmpError<C, L: ?Sized, R: ?Sized>: Sized {
        type Error;
    }
    trait Display<C, L: ?Sized, R: ?Sized> {
        fn show(&self, c: &C, l: &L, r: &R) -> String;
    }
    trait Cmp<L: ?Sized, R: ?Sized>: CmpError<Self, L, R> {
        fn test(&self, l: &L, r: &R) -> Result<(), Self::Error>;
    }
    #[derive(Clone, Copy, Debug)]
    struct Le;
    #[derive(Debug)]
    struct LeError;
    impl<L: ?Sized, R: ?Sized> CmpError<Le, L, R> for Le {
        type Error = LeError;
    }
    impl<L: ?Sized, R: ?Sized> Display<Le, L, R> for LeError {
        fn show(&self, _: &Le, _: &L, _: &R) -> String {
            "le".into()
        }
    }
    impl<R: ?Sized, L: ?Sized + PartialOrd<R>> Cmp<L, R> for Le {
        fn test(&self, l: &L, r: &R) -> Result<(), LeError> {
            if *l <= *r { Ok(()) } else { Err(LeError) }
        }
    }
    #[derive(Clone, Copy, Debug)]
    struct W<T>(T);
    impl<T> Deref for W<T> {
        type Target = T;
        fn deref(&self) -> &T {
            &self.0
        }
    }
    struct E<C, L, R> {
        #[allow(dead_code)]
        cmp: C,
        #[allow(dead_code)]
        lhs: L,
        #[allow(dead_code)]
        rhs: R,
    }
    trait Info {
        type VTable: Copy + 'static;
        const VTABLE: &'static Self::VTable;
        fn vtable(&self) -> &'static Self::VTable {
            Self::VTABLE
        }
    }
    impl<
        A: Deref + Debug,
        B: Deref + Debug,
        C: Cmp<
                <<<A as Deref>::Target as Deref>::Target as Deref>::Target,
                <<<B as Deref>::Target as Deref>::Target as Deref>::Target,
            >,
    > Info for E<&W<C>, &A, &B>
    where
        C::Error: Display<C, dyn Debug, dyn Debug>,
        A::Target: Deref,
        B::Target: Deref,
        <A::Target as Deref>::Target: Deref,
        <B::Target as Deref>::Target: Deref,
    {
        type VTable = u32;
        const VTABLE: &'static u32 = &7;
    }
    struct Source<'a, V>(#[allow(dead_code)] &'a V);
    impl<V: Info> Info for &Source<'_, V> {
        type VTable = V::VTable;
        const VTABLE: &'static V::VTable = V::VTABLE;
    }
    impl<V> Info for Source<'_, V> {
        type VTable = ();
        const VTABLE: &'static () = &();
    }
    pub fn main() {
        let e = E {
            cmp: &W(Le),
            lhs: &W(W(W(1usize))),
            rhs: &W(W(W(2usize))),
        };
        println!("{:?} {:?}", (&&Source(&e)).vtable(), (&&Source(&3u8)).vtable());
        println!("{:?} {}", Le.test(&1, &2), LeError.show(&Le, &1, &2));
    }
}

// The same where the impl asks for a Deref target of a Deref target
mod vtable_of_a_deref {
    use std::ops::Deref;
    #[derive(Clone, Copy, Debug)]
    struct W<T>(T);
    impl<T> Deref for W<T> {
        type Target = T;
        fn deref(&self) -> &T {
            &self.0
        }
    }
    struct E<L>(#[allow(dead_code)] L);
    trait Info {
        type VTable: Copy + 'static;
        const VTABLE: &'static Self::VTable;
        fn vtable(&self) -> &'static Self::VTable {
            Self::VTABLE
        }
    }
    impl<A: Deref> Info for E<&A>
    where
        A::Target: Deref,
        <A::Target as Deref>::Target: Deref,
    {
        type VTable = u32;
        const VTABLE: &'static u32 = &7;
    }
    struct Source<'a, V>(#[allow(dead_code)] &'a V);
    impl<V: Info> Info for &Source<'_, V> {
        type VTable = V::VTable;
        const VTABLE: &'static V::VTable = V::VTABLE;
    }
    impl<V> Info for Source<'_, V> {
        type VTable = ();
        const VTABLE: &'static () = &();
    }
    pub fn main() {
        let e = E(&W(W(W(1usize))));
        println!("{:?} {:?}", (&&Source(&e)).vtable(), (&&Source(&3u8)).vtable());
    }
}

// `(&&Source(&e)).name()` takes the impl for &Source where its bound holds
mod impl_for_the_reference {
    struct E;
    trait Info {
        fn name(&self) -> &'static str;
    }
    impl Info for E {
        fn name(&self) -> &'static str {
            "e"
        }
    }
    struct Source<'a, V>(#[allow(dead_code)] &'a V);
    impl<V: Info> Info for &Source<'_, V> {
        fn name(&self) -> &'static str {
            "ref"
        }
    }
    impl<V> Info for Source<'_, V> {
        fn name(&self) -> &'static str {
            "own"
        }
    }
    pub fn main() {
        let e = E;
        println!(
            "{} {} {}",
            (&&Source(&e)).name(),
            (&&Source(&3u8)).name(),
            Source(&e).name()
        );
    }
}

// `C::Error` of a supertrait with arguments, beside a blanket impl's Error
mod result_through_a_pointer {
    trait Other {
        type Error: Default;
        fn other(&self) -> Self::Error {
            Default::default()
        }
    }
    impl<T> Other for T {
        type Error = u8;
    }
    struct Le;
    trait A<C, L: ?Sized> {
        type Error;
    }
    trait B<L: ?Sized>: A<Self, L> + Sized {
        fn t(&self, l: &L) -> Result<(), Self::Error>;
    }
    struct Ee;
    impl Default for Ee {
        fn default() -> Ee {
            Ee
        }
    }
    impl<L: ?Sized> A<Le, L> for Le {
        type Error = Ee;
    }
    impl<L: ?Sized> B<L> for Le {
        fn t(&self, _: &L) -> Result<(), Ee> {
            Err(Ee)
        }
    }
    fn f<C: B<u8>>(c: C, o: *mut ()) {
        let o = o as *mut Result<(), C::Error>;
        unsafe {
            o.write(c.t(&1));
        }
    }
    pub fn main() {
        let mut r: Result<(), Ee> = Ok(());
        f(Le, &mut r as *mut _ as *mut ());
        println!("{} {}", r.is_err(), 1i8.other());
    }
}

fn main() {
    compare_targets::main();
    beside_another_test::main();
    vtable_by_reference::main();
    vtable_of_a_deref::main();
    impl_for_the_reference::main();
    result_through_a_pointer::main();
}
