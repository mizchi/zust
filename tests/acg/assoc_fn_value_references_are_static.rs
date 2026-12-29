// References to associated fns as values (`&X::format`, `&<X as Tr>::format`) live as long as static data, as
// references to free fns do.

mod in_fns {
    trait F {
        fn format(v: &Self) -> String;
    }
    impl F for i32 {
        fn format(v: &i32) -> String {
            format!("<{v}>")
        }
    }
    fn free(v: &i32) -> String {
        format!("[{v}]")
    }
    fn a<'a>() -> &'a dyn Fn(&i32) -> String {
        &free
    }
    fn b<'a>() -> &'a dyn Fn(&i32) -> String {
        &<i32 as F>::format
    }
    fn c<'a>() -> &'a dyn Fn(&i32) -> String {
        &i32::format
    }
    fn d<'a, X: F + 'a>() -> &'a dyn Fn(&X) -> String {
        &<X as F>::format
    }
    struct W<'a, X>(&'a dyn Fn(&X) -> String);
    fn e<'a, X: F + 'a>() -> W<'a, X> {
        W(&X::format)
    }
    pub fn main() {
        println!(
            "{} {} {} {} {}",
            a()(&1),
            b()(&2),
            c()(&3),
            d::<i32>()(&4),
            (e::<i32>().0)(&5)
        );
    }
}

mod in_struct {
    trait Ranged {
        type ValueType;
    }
    trait ValueFormatter<V> {
        fn format(v: &V) -> String {
            let _ = v;
            "x".to_string()
        }
    }
    struct R(i32);
    impl Ranged for R {
        type ValueType = i32;
    }
    impl ValueFormatter<i32> for R {
        fn format(v: &i32) -> String {
            format!("<{v}>")
        }
    }
    struct Axes<'b, X: Ranged> {
        p: std::marker::PhantomData<&'b X>,
        n: i32,
        f: &'b dyn Fn(&X::ValueType) -> String,
        target: Option<&'b mut R>,
    }
    impl<'b, X, XT> Axes<'b, X>
    where
        X: Ranged<ValueType = XT> + ValueFormatter<XT>,
    {
        fn new(chart: &'b mut R) -> Self {
            Self {
                p: std::marker::PhantomData,
                n: chart.0,
                f: &X::format,
                target: Some(chart),
            }
        }
    }
    pub fn main() {
        let mut c = R(4);
        let a: Axes<R> = Axes::new(&mut c);
        println!("{} {}", a.n, (a.f)(&5));
        if let Some(c) = a.target {
            c.0 += 1;
            println!("{}", c.0);
        }
    }
}

fn main() {
    in_fns::main();
    in_struct::main();
}
