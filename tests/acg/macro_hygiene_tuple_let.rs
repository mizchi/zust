// A macro body's tuple-pattern `let (i, o) = ..` is hygienic, as a plain `let o` is: the `o` a recursive expansion
// passes on (nom's `tuple_trait_inner!`) keeps apart from the next expansion's own `o`. And a name the let's own
// initializer calls, `let (i, sign) = sign(x);` (nom's `ints!`), is the item's there, not renamed with the local.
macro_rules! succ (
    (0, $submac:ident ! ($($rest:tt)*)) => ($submac!(1, $($rest)*));
    (1, $submac:ident ! ($($rest:tt)*)) => ($submac!(2, $($rest)*));
);

macro_rules! inner (
    ($it:tt, $self:expr, (), $head:ident $($id:ident)+) => ({
        let (i, o) = $self.$it;
        let _ = i;
        succ!($it, inner!($self, ( o ), $($id)+))
    });
    ($it:tt, $self:expr, ($($parsed:tt)*), $head:ident $($id:ident)+) => ({
        let (i, o) = $self.$it;
        let _ = i;
        succ!($it, inner!($self, ($($parsed)* , o), $($id)+))
    });
    ($it:tt, $self:expr, ($($parsed:tt)*), $head:ident) => ({
        let (i, o) = $self.$it;
        let _ = i;
        ($($parsed)* , o)
    });
);

fn sign(x: i32) -> (i32, bool) {
    (x.abs(), x >= 0)
}

macro_rules! signed {
    ($x:expr) => {{
        let (i, sign) = sign($x);
        if sign { i } else { -i }
    }};
}

macro_rules! plain {
    ($x:expr) => {{
        let sign = sign($x);
        sign.1
    }};
}

// (a fn of the name in the body: it is renamed with the binding, and so is the initializer's call)
macro_rules! local_fn {
    () => {{
        fn sign(x: i32) -> i32 { x * 100 }
        let sign = sign(3);
        sign + 1
    }};
}

// (a fn of the name in an inner block is not in the let's scope: the initializer calls the outer `sign`)
macro_rules! inner_fn {
    () => {{
        {
            fn sign(x: i32) -> i32 { x * 100 }
            let _ = sign(0);
        }
        let sign = sign(-5).0;
        sign
    }};
}

struct S {
    f: i32,
}

fn value(x: i32) -> i32 {
    x + 40
}

// (a field's `:` is no path's `::`: `value(1)` is the initializer's call of the outer fn)
macro_rules! field_call {
    ($e:expr) => {{
        let (value,) = (S { f: value(1) }.f,);
        value + $e
    }};
}

macro_rules! shadow {
    ($e:expr) => {{
        let (a, (b, _)) = (1, (2, 3));
        a + b + $e
    }};
}

fn main() {
    let t = ((0, 1u8), (0, "b"), (0, 3.5f64));
    let r: (u8, &str, f64) = inner!(0, t, (), A B C);
    println!("{:?}", r);
    let t2 = ((0, 1u8), (0, "b"));
    let r2: (u8, &str) = inner!(0, t2, (), A B);
    println!("{:?}", r2);
    println!("{} {}", signed!(-7), signed!(4));
    println!("{} {}", plain!(-1), plain!(2));
    let a = 10;
    let b = 20;
    println!("{}", shadow!(a * b));
    println!("{} {}", local_fn!(), inner_fn!());
    println!("{}", field_call!(2));
}
