fn accept<T, F: Fn(&T) -> bool>(value: &T, predicate: F) -> bool {
    predicate(value)
}

fn forward<T, F: Fn(&T) -> bool>(value: &T, predicate: F) -> bool {
    accept(value, &predicate)
}

fn main() {
    let cutoff = 7u32;
    let predicate = |value: &u32| *value > cutoff;
    println!("{} {}", forward(&8u32, &predicate), forward(&5u32, &predicate));
}
