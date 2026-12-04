// `p as *const [_; N]` from a slice: the array's elements are the slice's (bytes' `get_u16` reads an integer through
// `*(src as *const _ as *const [_; SIZE])`).
fn rd(s: &[u8]) -> Option<u16> {
    const SIZE: usize = core::mem::size_of::<u16>();
    s.get(..SIZE).map(|src| unsafe { u16::from_be_bytes(*(src as *const _ as *const [_; SIZE])) })
}
fn rd2(s: &[u8]) -> u32 {
    let p = s as *const _ as *const [_; 4];
    u32::from_le_bytes(unsafe { *p })
}
fn first_two(a: &[u16; 4]) -> [u16; 2] {
    unsafe { *(a as *const [u16; 4] as *const [_; 2]) }
}
// (the `_` is what the value's uses say, not the source's element: an `i16` read out of bytes)
fn wide(s: &[u8]) -> i16 {
    let p = s as *const [u8] as *const [_; 1];
    let a: [i16; 1] = unsafe { std::ptr::read_unaligned(p) };
    a[0]
}
fn as_mut(s: &mut [u8]) {
    let p = s as *mut [u8] as *mut [_; 2];
    let one: u8 = 9;
    unsafe { (*p)[1] = one };
}
// (the expected pointer type decides where there is one)
fn expected(s: &[u8]) -> i16 {
    let p: *const [i8; 2] = s.as_ptr() as *const [_; 2];
    i16::from_le_bytes(unsafe { [(*p)[0] as u8, (*p)[1] as u8] })
}
fn main() {
    println!("{:?} {:?} {}", rd(&[1, 2, 3]), rd(&[1]), rd2(&[1, 0, 0, 0]));
    println!("{:?}", first_two(&[5, 6, 7, 8]));
    let mut b = [1u8, 2, 3];
    as_mut(&mut b);
    println!("{:?} {} {}", b, expected(&[0xff, 0x7f]), wide(&[0x34, 0x12]));
}
