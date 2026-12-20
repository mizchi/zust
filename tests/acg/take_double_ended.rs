fn main() {
    let values = [1u8, 2, 3, 4, 5];
    let mut it = values.iter().take(3);
    println!("{:?} {:?} {:?}", it.next(), it.next_back(), it.next_back());
    println!("{:?}", it.next_back());
    println!(
        "{:?}",
        values.iter().take(8).rev().copied().collect::<Vec<_>>()
    );
}
