trait Construct<T> {
    fn make<U>(value: T, extra: U) -> Self;
    fn pair<U>(_: &Self, value: T, extra: U) -> (T, U) {
        (value, extra)
    }
}

impl<T> Construct<T> for isize {
    fn make<U>(_: T, _: U) -> isize { 12 }
}

impl Construct<f64> for bool {
    fn make<U>(_: f64, _: U) -> bool { true }
}

fn main() {
    let flag: bool = Construct::<f64>::make::<i16>(1.5, 4);
    let (x, y) = Construct::<f64>::pair::<isize>(&0, 2.5, 8);
    println!("{} {} {} {}", flag, x, y, std::mem::size_of_val(&y));
}
