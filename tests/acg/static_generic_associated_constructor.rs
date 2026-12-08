use core::marker::PhantomData;

struct Slot<T> {
    word: u32,
    marker: PhantomData<T>,
}

impl<T> Slot<T> {
    const NEW: Self = Self::new();

    const fn new() -> Self {
        Self { word: 42, marker: PhantomData }
    }
}

struct Pool<T, const N: usize> {
    slots: [Slot<T>; N],
}

impl<T, const N: usize> Pool<T, N> {
    const fn new() -> Self {
        Self { slots: [Slot::NEW; N] }
    }
}

static SLOT: Slot<u64> = Slot::<u64>::NEW;
static POOL: Pool<u32, 2> = Pool::new();

fn main() {
    println!("{} {} {}", SLOT.word, POOL.slots[0].word, POOL.slots[1].word);
}
