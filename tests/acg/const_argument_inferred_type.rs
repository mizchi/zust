struct Storage<const WORDS: usize>([u8; WORDS]);

const fn words<T: Copy>(_value: T) -> usize {
    4
}

static MEMORY: Storage<{ words::<_>(42u32) }> = Storage([1, 2, 3, 4]);

fn main() {
    println!("{} {}", MEMORY.0.len(), MEMORY.0[3]);
}
