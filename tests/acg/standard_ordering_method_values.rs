fn compare<T: Ord, F: Fn(&T, &T) -> bool>(f: F, a: &T, b: &T) -> bool {
    f(a, b)
}

fn less<T: Ord>(a: &T, b: &T) -> bool {
    compare(T::lt, a, b)
}

fn relations<T: ?Sized + PartialOrd>(a: &T, b: &T) -> [bool; 4] {
    let lt: fn(&T, &T) -> bool = T::lt;
    let le: fn(&T, &T) -> bool = T::le;
    let gt: fn(&T, &T) -> bool = <T as PartialOrd>::gt;
    let ge: fn(&T, &T) -> bool = T::ge;
    [lt(a, b), le(a, b), gt(a, b), ge(a, b)]
}

#[derive(PartialEq)]
struct Override(u8);
impl PartialOrd for Override {
    fn partial_cmp(&self, _: &Self) -> Option<std::cmp::Ordering> {
        None
    }
    fn lt(&self, other: &Self) -> bool {
        self.0 < other.0
    }
}

fn main() {
    assert!(less(&1u8, &2));
    assert_eq!(relations("a", "b"), [true, true, false, false]);
    assert_eq!(relations(&f32::NAN, &1.0), [false, false, false, false]);
    assert_eq!(
        relations(&Override(1), &Override(2)),
        [true, false, false, false]
    );
}
