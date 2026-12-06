fn main() {
    let string = String::from("café").into_boxed_str();
    let addr = string.as_ptr();
    let mut bytes = string.into_boxed_bytes();
    bytes[0] = b'C';
    println!("{} {:?}", bytes.as_ptr() == addr, &*bytes);

    let empty = str::into_boxed_bytes(String::new().into_boxed_str());
    println!("{}", empty.is_empty());
}
