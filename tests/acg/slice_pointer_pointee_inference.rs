struct RawParts<T> {
    data: *mut T,
    length: usize,
}

impl<T> RawParts<T> {
    fn empty() -> Self {
        let buf = &mut [];
        Self { data: buf.as_mut_ptr(), length: buf.len() }
    }
}

fn no_data() -> *const u16 {
    let buf = [];
    buf.as_ptr()
}

fn main() {
    let words = RawParts::<u64>::empty();
    let bytes = RawParts::<u8>::empty();
    println!("{} {} {}", words.length, bytes.length, no_data().is_null());
    println!("{} {}", words.data.is_null(), bytes.data.is_null());
}
