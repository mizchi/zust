struct First<T>(T);

impl<T> FromIterator<T> for First<T> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        First(items.into_iter().next().unwrap())
    }
}

fn identity<T>() -> impl Fn(T) -> T {
    |x| x
}

trait Apply<T> {}
impl<T, F: Fn(T) -> T> Apply<T> for F {}

fn run<T, F: Apply<T> + Fn(T) -> T>(f: First<F>, value: T) -> T {
    (f.0)(value)
}

fn main() {
    let f = [()].into_iter().map(|_| identity()).collect::<First<_>>();
    let x = run(f, 17u16);
    assert_eq!(x, 17u16);
    println!("{}", x);
}
