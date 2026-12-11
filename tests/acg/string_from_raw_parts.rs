fn main() {
    let mut text = String::with_capacity(24);
    text.push_str("rust");
    let mut bytes = text.into_bytes();
    let (ptr, len, capacity) = (bytes.as_mut_ptr(), bytes.len(), bytes.capacity());
    std::mem::forget(bytes);

    let mut restored = unsafe { String::from_raw_parts(ptr, len, capacity) };
    assert_eq!(restored.capacity(), capacity);
    assert!(unsafe { restored.as_mut_vec().as_mut_ptr() } == ptr);
    restored.push('!');
    assert_eq!(restored.as_str(), "rust!");
}
