use std::cell::Cell;

struct Values<T>(Vec<T>);

impl<T> FromIterator<T> for Values<T> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        Self(items.into_iter().collect())
    }
}

struct Record<T> {
    values: Values<T>,
    flag: bool,
}

fn base(order: &Cell<u32>) -> Record<u32> {
    assert_eq!(order.get(), 1);
    order.set(2);
    Record { values: Values(vec![]), flag: true }
}

fn collect(order: &Cell<u32>) -> Record<u32> {
    Record {
        values: [21u32].into_iter().map(|x| {
            assert_eq!(order.get(), 0);
            order.set(1);
            x * 2
        }).collect(),
        ..base(order)
    }
}

fn main() {
    let order = Cell::new(0);
    let record = collect(&order);
    assert!(record.flag);
    assert_eq!(order.get(), 2);
    println!("{}", record.values.0[0]);
}
