trait Repr {
    type Stored;
}
impl Repr for u16 { type Stored = [u8; 2]; }
impl Repr for u32 { type Stored = [u8; 4]; }

struct Early<T> {
    _marker: T,
    words: &'static Words<u16>,
}

#[repr(transparent)]
struct Words<T: Repr>([T::Stored]);

impl<T: Repr> Words<T> {
    #[inline(never)]
    fn from_slice(slice: &[T::Stored]) -> &Self {
        unsafe { &*(slice as *const [T::Stored] as *const Self) }
    }

    #[inline(never)]
    fn as_slice(&self) -> &[T::Stored] {
        &self.0
    }
}

#[inline(never)]
fn early_read(early: Early<u8>) -> u8 {
    early.words.as_slice()[1][0]
}

fn main() {
    let short = Words::<u16>::from_slice(&[[10, 11], [12, 13]]);
    let long = Words::<u32>::from_slice(&[[20, 21, 22, 23], [24, 25, 26, 27]]);
    println!("{} {}", early_read(Early { words: short, _marker: 0 }), long.as_slice()[1][0]);
    println!("{}", core::mem::size_of::<&Words<u16>>());
}
