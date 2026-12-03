// `str::from_utf8_unchecked_mut`: the bytes as a `&mut str` (uuid's encode buffers).
use std::mem::MaybeUninit;
use std::slice;
unsafe fn init(buffer: &mut [MaybeUninit<u8>]) -> &mut [u8] {
    unsafe { slice::from_raw_parts_mut(buffer.as_mut_ptr().cast(), buffer.len()) }
}
unsafe fn init_str(buffer: &mut [MaybeUninit<u8>]) -> &mut str {
    let buffer = unsafe { slice::from_raw_parts_mut(buffer.as_mut_ptr().cast(), buffer.len()) };
    unsafe { std::str::from_utf8_unchecked_mut(buffer) }
}
fn main() {
    let mut b = [MaybeUninit::<u8>::uninit(); 4];
    for (i, x) in b.iter_mut().enumerate() { x.write(b'a' + i as u8); }
    let s = unsafe { init(&mut b) };
    s[0] = b'z';
    println!("{:?}", s);
    let t = unsafe { init_str(&mut b) };
    t.make_ascii_uppercase();
    println!("{}", t);
}
