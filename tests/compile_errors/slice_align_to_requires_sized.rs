fn main() {
    let _ = unsafe { [0u8; 4].align_to::<[u16]>() };
}
