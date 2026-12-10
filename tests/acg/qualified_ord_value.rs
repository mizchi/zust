use std::cmp::Ordering;

fn compare<K>(a: &K, b: &K) -> Ordering
where
    K: Ord,
{
    let cmp: fn(&K, &K) -> Ordering = <K as Ord>::cmp;
    cmp(a, b)
}

#[derive(PartialEq, Eq)]
struct Descending(u8);

impl Ord for Descending {
    fn cmp(&self, other: &Self) -> Ordering {
        other.0.cmp(&self.0)
    }
}

impl PartialOrd for Descending {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn main() {
    assert_eq!(compare(&"a", &"z"), Ordering::Less);
    assert_eq!(compare(&Descending(1), &Descending(2)), Ordering::Greater);

    let cmp: fn(&u8, &u8) -> Ordering = <u8 as std::cmp::Ord>::cmp;
    assert_eq!(cmp(&1, &2), Ordering::Less);
    let cmp_unit: fn(&(), &()) -> Ordering = <() as Ord>::cmp;
    assert_eq!(cmp_unit(&(), &()), Ordering::Equal);
}
