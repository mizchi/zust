fn main() {
    let values = &[3u16, 7, 11][..];
    let _ = values[1..].as_mut_ptr_range();
}
