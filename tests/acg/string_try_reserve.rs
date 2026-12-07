fn main() {
    let mut text = String::from("é");
    let reserved = text.try_reserve(32).is_ok();
    let capacity = text.capacity();
    println!("{reserved} {} {}", capacity >= text.len() + 32, text);

    let overflow = text.try_reserve(usize::MAX).is_err();
    println!("{overflow} {} {}", text.capacity() == capacity, text);

    let mut exact = String::from("Å");
    let reserved = exact.try_reserve_exact(16).is_ok();
    let capacity = exact.capacity();
    println!("{reserved} {} {}", capacity >= exact.len() + 16, exact);

    let overflow = exact.try_reserve_exact(usize::MAX).is_err();
    println!("{overflow} {} {}", exact.capacity() == capacity, exact);
}
