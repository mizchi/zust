// An assertion's or a panic's message arguments take their types as format!'s do: `8 * size_of::<T>()` is a usize by
// the call's result (rav1e's `assert!(8 * size_of::<T>() >= depth, "u{}", 8 * size_of::<T>())`)

fn bits<T: Copy>(depth: usize) -> usize {
    assert!(8 * std::mem::size_of::<T>() >= depth, "u{} below depth {}", 8 * std::mem::size_of::<T>(), depth);
    8 * std::mem::size_of::<T>()
}

fn check(x: usize) -> usize {
    if x > 100 {
        panic!("{} over", 8 * std::mem::size_of::<u16>());
    }
    debug_assert!(x < 1000, "{}", 4 * core::mem::align_of::<u64>());
    assert_eq!(x % 2, 0, "odd: {}", 2 * std::mem::size_of::<u32>());
    assert_ne!(x, 3, "three: {w}", w = 3 * std::mem::size_of::<u8>());
    x / 2
}

fn main() {
    println!("{} {}", bits::<u16>(10), bits::<u64>(64));
    println!("{}", check(4));
}
