// A static whose initializer calls a generic impl's const fn with no turbofish, `Vec::new()` of a heapless-style
// vector (embassy-time's `static DRIVER`): an empty vector
use std::marker::PhantomData;
use std::mem::MaybeUninit;
use std::sync::Mutex;

pub trait LenType: Copy {
    const ZERO: Self;
    fn to_usize(self) -> usize;
}

impl LenType for usize {
    const ZERO: Self = 0;
    fn to_usize(self) -> usize {
        self
    }
}

pub struct Storage<B> {
    buffer: B,
}

pub struct VecInner<T, L: LenType, S> {
    phantom: PhantomData<T>,
    len: L,
    buffer: S,
}

pub type Vec<T, const N: usize> = VecInner<T, usize, Storage<[MaybeUninit<T>; N]>>;

const fn check_capacity<const N: usize>() {
    assert!(N < 1 << 20);
}

impl<T, L: LenType, const N: usize> VecInner<T, L, Storage<[MaybeUninit<T>; N]>> {
    const INIT: [MaybeUninit<T>; N] = [const { MaybeUninit::uninit() }; N];

    pub const fn new() -> Self {
        const { check_capacity::<N>() }
        Self { phantom: PhantomData, len: L::ZERO, buffer: Storage { buffer: Self::INIT } }
    }

    pub fn len(&self) -> usize {
        self.len.to_usize()
    }

    pub fn capacity(&self) -> usize {
        self.buffer.buffer.len()
    }
}

pub struct Queue {
    timers: Vec<u64, 8>,
}

impl Queue {
    pub const fn new() -> Self {
        Self { timers: Vec::new() }
    }
}

struct Inner {
    started: Option<u32>,
    queue: Queue,
}

static DRIVER: Mutex<Inner> = Mutex::new(Inner { started: None, queue: Queue::new() });

fn main() {
    let inner = DRIVER.lock().unwrap();
    println!("{:?} {} {}", inner.started, inner.queue.timers.len(), inner.queue.timers.capacity());
}
