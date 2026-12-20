fn take(p: *const u8) {
    println!("{}", p.is_null());
}
fn main() {
    let v = Some(vec![1u8]);
    take(v.as_ref().map_or(std::ptr::null_mut(), |s| s.as_ptr()));
}
