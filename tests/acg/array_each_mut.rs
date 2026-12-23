fn borrow<const N: usize>(items: &mut [u8; N]) -> [&mut u8; N] {
    items.each_mut()
}
fn main() {
    let mut items = [1u8, 2, 3];
    let result = items.each_mut().map(|x| {
        *x += 2;
        *x
    });
    assert_eq!(result, [3, 4, 5]);
    let [a, b, c] = borrow(&mut items);
    *a = *b + *c;
    println!("{:?}", items);
    let mut empty: [String; 0] = [];
    assert!(empty.each_mut().is_empty());
}
