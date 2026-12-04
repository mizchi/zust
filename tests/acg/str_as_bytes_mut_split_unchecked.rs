// `str::as_bytes_mut` (unsafe) and the unchecked `split_at` of slices (zeroize, fixedbitset)
fn main() {
    let mut s = String::from("hello");
    unsafe {
        s.as_mut_str().as_bytes_mut()[0] = b'j';
    }
    println!("{s}");
    let mut b: Box<str> = "abc".into();
    for byte in unsafe { b.as_bytes_mut() } {
        *byte = b'z';
    }
    println!("{b}");
    let mut v = [1, 2, 3, 4, 5];
    let (l, r) = unsafe { v.split_at_mut_unchecked(2) };
    l[0] = 9;
    r[0] = 7;
    let (l2, r2) = unsafe { v.split_at_unchecked(3) };
    println!("{:?} {:?}", l2, r2);
    let w: Vec<u8> = vec![1, 2, 3];
    let (x, y) = unsafe { w.split_at_unchecked(1) };
    println!("{:?} {:?}", x, y);
}
