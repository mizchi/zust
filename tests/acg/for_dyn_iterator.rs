fn total(items: &mut dyn Iterator<Item = u16>) -> u16 {
    let mut sum = 0u16;
    for item in items {
        sum += item;
    }
    sum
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
}

fn advance(mut items: &mut dyn Iterator<Item = u16>) {
    for item in &mut items {
        assert_eq!(item, 1);
        break;
    }
    assert_eq!(items.next(), Some(2));
}
