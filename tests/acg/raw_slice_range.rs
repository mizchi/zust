fn main() {
    let mut bytes = [1u8, 2, 3, 4];
    let part = std::ptr::addr_of_mut!(bytes[1..3]);
    unsafe { (*part)[0] = 9; }
    let tail = std::ptr::addr_of!(bytes[1..]);
    let head = &raw const (bytes[..2]);
    unsafe { println!("{:?} {:?}", &*head, &*tail); }
}
