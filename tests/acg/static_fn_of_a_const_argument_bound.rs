// A static fn of a parameter's bound whose const argument is the fn's own, `P::modulus()` of `P: Params<L>`.

// a const parameter of the impl
mod bound {
    trait Params<const L: usize> {
        fn modulus() -> [u32; L];
    }
    struct Elem<P: Params<L>, const L: usize>([u32; L], std::marker::PhantomData<P>);
    impl<P: Params<L>, const L: usize> Elem<P, L> {
        fn first() -> u32 {
            P::modulus()[0]
        }
    }
    struct Q;
    impl Params<4> for Q {
        fn modulus() -> [u32; 4] {
            [7; 4]
        }
    }
    pub fn main() {
        println!("{}", Elem::<Q, 4>::first());
    }
}

// a where clause, and a free fn
mod where_clause {
    trait Params<const L: usize> {
        fn modulus() -> [u32; L];
    }
    struct Elem<P, const L: usize>([u32; L], std::marker::PhantomData<P>);
    impl<P, const L: usize> Elem<P, L>
    where
        P: Params<L>,
    {
        fn first() -> u32 {
            let m = P::modulus();
            m[0]
        }
    }
    fn free<P: Params<L>, const L: usize>() -> u32 {
        P::modulus()[1]
    }
    struct Q;
    impl Params<4> for Q {
        fn modulus() -> [u32; 4] {
            [7; 4]
        }
    }
    pub fn main() {
        println!("{} {}", Elem::<Q, 4>::first(), free::<Q, 4>());
    }
}

// written with the trait
mod qualified {
    trait Params<const L: usize> {
        fn modulus() -> [u32; L];
    }
    fn free<P: Params<L>, const L: usize>() -> u32 {
        P::modulus()[1]
    }
    fn full<P: Params<L>, const L: usize>() -> u32 {
        <P as Params<L>>::modulus()[1]
    }
    fn wher<P, const L: usize>() -> u32
    where
        P: Params<L>,
    {
        <P as Params<L>>::modulus()[1]
    }
    fn two<const L: usize, P>() -> u32
    where
        P: Params<L>,
    {
        let m = P::modulus();
        m[1]
    }
    struct Q;
    impl Params<4> for Q {
        fn modulus() -> [u32; 4] {
            [7; 4]
        }
    }
    pub fn main() {
        println!(
            "{} {} {} {}",
            free::<Q, 4>(),
            full::<Q, 4>(),
            wher::<Q, 4>(),
            two::<4, Q>()
        );
    }
}

fn main() {
    bound::main();
    where_clause::main();
    qualified::main();
}
