// `T::f` and `Self::f` of a trait with parameters: the fn of the impl for the arguments that the bound has, called or as
// a value, and those of a supertrait.
struct S;
struct Meters;
struct Feet;

trait Unit {
    const NAME: &'static str;
}
impl Unit for Meters {
    const NAME: &'static str = "m";
}
impl Unit for Feet {
    const NAME: &'static str = "ft";
}

trait Show<U: Unit> {
    fn scale(n: u32) -> String {
        format!("{}{}", n, U::NAME)
    }

    fn show(&self, n: u32) -> String {
        Self::scale(n)
    }

    fn all(&self, ns: &[u32]) -> Vec<String> {
        ns.iter().copied().map(Self::scale).collect()
    }

    fn by_value(&self, n: u32) -> String {
        let f = Self::show;
        f(self, n)
    }
}

impl Show<Meters> for S {}
impl Show<Feet> for S {
    fn scale(n: u32) -> String {
        format!("{} feet", n)
    }
}

trait Report<U: Unit>: Show<U> {
    fn line(&self, n: u32) -> String {
        format!("[{} {}]", Self::scale(n), help::<Self, U>(self, n))
    }
}

impl Report<Meters> for S {}
impl Report<Feet> for S {}

fn help<T: Show<U> + ?Sized, U: Unit>(t: &T, n: u32) -> String {
    t.show(n + 1)
}

fn path<T: Show<U>, U: Unit>(n: u32) -> String {
    T::scale(n)
}

fn value<T: Show<U>, U: Unit>() -> fn(u32) -> String {
    T::scale
}

fn mapped<T: Show<Feet>>(n: u32) -> Option<String> {
    Some(n).map(T::scale)
}

fn method<T: Show<U>, U: Unit>(t: &T) -> String {
    T::show(t, 5)
}

fn over<T: Report<U>, U: Unit>(t: &T) -> String {
    T::line(t, 6) + &T::scale(7)
}

fn main() {
    println!("{} {}", path::<S, Meters>(1), path::<S, Feet>(1));
    println!("{} {}", value::<S, Meters>()(2), value::<S, Feet>()(2));
    println!("{:?}", mapped::<S>(3));
    println!("{} {}", method::<S, Meters>(&S), method::<S, Feet>(&S));
    println!("{} {}", over::<S, Meters>(&S), over::<S, Feet>(&S));
    println!("{:?} {:?}", Show::<Meters>::all(&S, &[1, 2]), Show::<Feet>::all(&S, &[1, 2]));
    println!("{} {}", <S as Show<Meters>>::by_value(&S, 4), <S as Show<Feet>>::by_value(&S, 4));
}
