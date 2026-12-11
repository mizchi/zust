struct Items(i32);

impl<'a> IntoIterator for &'a mut Items {
    type Item = &'a mut i32;
    type IntoIter = std::option::IntoIter<Self::Item>;

    fn into_iter(self) -> Self::IntoIter {
        Some(&mut self.0).into_iter()
    }
}

fn main() {
    let mut items = Items(2);
    for value in Some(&mut items).into_iter().flatten() {
        *value += 5;
    }
    assert_eq!(items.0, 7);

    let mut values = [[1, 2], [3, 4]].into_iter().flatten();
    assert_eq!(values.next(), Some(1));
    assert_eq!(values.next(), Some(2));
    assert_eq!(values.next(), Some(3));
    assert_eq!(values.next(), Some(4));
    assert_eq!(values.next(), None);
}
