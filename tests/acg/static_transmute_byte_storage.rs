use core::mem::MaybeUninit;

const WORD: u32 = 0x0403_0201;

#[repr(C)]
struct Storage {
    bytes: [MaybeUninit<u8>; 4],
    align: [u32; 0],
}

static STORAGE: Storage = unsafe { core::mem::transmute(WORD) };

fn main() {
    let bytes = STORAGE.bytes.map(|byte| unsafe { byte.assume_init() });
    assert_eq!(bytes, WORD.to_ne_bytes());
    assert_eq!(core::mem::align_of_val(&STORAGE), 4);
    println!("{bytes:?}");
}
