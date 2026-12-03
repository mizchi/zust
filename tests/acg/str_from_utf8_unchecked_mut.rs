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
fn increment(value: u8) -> u8 { value + 1 }
fn call_pointer(from_utf8_unchecked_mut: fn(u8) -> u8) -> u8 {
    from_utf8_unchecked_mut(1)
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
    let from_utf8_unchecked = |value: u8| value.wrapping_add(2);
    let from_utf8_unchecked_mut = |value: u8| value.wrapping_add(3);
    assert_eq!(from_utf8_unchecked(5).wrapping_add(1), 8);
    assert_eq!(from_utf8_unchecked_mut(5).wrapping_add(1), 9);
    assert_eq!(call_pointer(increment), 2);
}
