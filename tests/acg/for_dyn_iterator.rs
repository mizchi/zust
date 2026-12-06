fn total(items: &mut dyn Iterator<Item = u16>) -> u16 {
    let mut sum = 0u16;
    for item in items {
        sum += item;
    }
    sum
}

fn boxed_items() -> Box<dyn Iterator<Item = u8>> {
    Box::new([1u8, 2, 3].into_iter())
}

fn adapted() -> impl Iterator<Item = u8> {
    boxed_items().map(|value| value * 2)
}

fn flattened() -> impl Iterator<Item = u8> {
    [0u8, 1].into_iter().flat_map(|_| boxed_items())
}

fn main() {
    advance(&mut [1u16, 2].into_iter());
    let mut concrete = [2u16, 5, 7].into_iter();
    let boxed: Box<dyn Iterator<Item = u16>> = Box::new([11u16, 13].into_iter());
    let mut sum = 0u16;
    for item in boxed {
        sum += item;
    }
    println!("{} {}", total(&mut concrete), sum);
    let mut mapped = adapted();
    println!("{:?} {:?}", mapped.next(), mapped.size_hint());
    let mut flat = flattened();
    let mut filtered = Iterator::filter(boxed_items(), |value| *value > 1);
    println!("{:?} {:?} {:?}", flat.next(), flat.next(), filtered.next());
}

fn advance(mut items: &mut dyn Iterator<Item = u16>) {
    for item in &mut items {
        assert_eq!(item, 1);
        break;
    }
    assert_eq!(items.next(), Some(2));
}
