type ValuesIter<'a> = Box<dyn Iterator<Item = &'a u8> + 'a>;

struct Item(u8);

impl Item {
    fn as_value(&self) -> Option<&u8> {
        Some(&self.0)
    }
}

struct Array(Vec<Item>);

impl Array {
    fn iter(&self) -> ValuesIter<'_> {
        Box::new(self.iter_values())
    }

    fn iter_values(&self) -> impl Iterator<Item = &u8> {
        self.0.iter().filter_map(Item::as_value)
    }
}

fn main() {
    let array = Array(vec![Item(7)]);
    let mut values = array.iter();
    assert_eq!(values.next(), Some(&7));
}
