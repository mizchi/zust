use std::collections::BTreeMap;
use std::ops::Bound;

fn first_after(map: &BTreeMap<u64, u64>, lower: u64) -> Option<u64> {
    map.range((Bound::Excluded(lower), Bound::Unbounded)).next().map(|(&key, _)| key)
}

fn main() {
    let mut map = BTreeMap::new();
    map.insert(2u64, 20u64);
    map.insert(4, 40);
    map.insert(6, 60);
    assert_eq!(first_after(&map, 2), Some(4));
    assert_eq!(first_after(&map, 6), None);
    assert_eq!(map.range((Bound::Included(&2), Bound::Included(&4))).count(), 2);
    assert_eq!(map.range(2..4).count(), 1);
    assert_eq!(map.range(..=4).count(), 2);
    assert_eq!(map.range(4..).count(), 2);
    assert_eq!(map.range(..).count(), 3);

    let mut words = BTreeMap::new();
    words.insert(String::from("ant"), 1);
    words.insert(String::from("bear"), 2);
    words.insert(String::from("cat"), 3);
    let mut range = words.range::<str, _>((Bound::Excluded("ant"), Bound::Included("bear")));
    assert_eq!(range.next().map(|(_, &value)| value), Some(2));
    assert_eq!(range.next(), None);
}
