use core::mem::MaybeUninit;

const WORD: u32 = 42;
static STORAGE: [MaybeUninit<u8>; 8] = unsafe { core::mem::transmute(WORD) };

fn main() {
    println!("{}", unsafe { STORAGE[0].assume_init() });
}
