fn main() {
    let values = [1u8, 2, 3];
    let mut iter = values.iter().filter(|x| **x > 1).enumerate();
    let _ = iter.next_back();
}
