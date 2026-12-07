use std::collections::VecDeque;

fn main() {
    let mut values = VecDeque::new();
    values.push_back(3u8);
    values.push_front(2u8);
    let shared: Vec<_> = [&1u8].into_iter().chain(&values).copied().collect();
    let zipped: Vec<_> = [7u8, 8].into_iter().zip(&values).map(|(a, b)| a + *b).collect();
    let owned: Vec<_> = [1u8].into_iter().chain(values).collect();
    println!("{:?} {:?} {:?}", shared, owned, zipped);
}
