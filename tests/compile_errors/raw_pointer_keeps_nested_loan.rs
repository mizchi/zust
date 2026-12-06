fn main() {
    let mut value = 1u8;
    let references = unsafe { std::ptr::read(&[&value]) };
    value = 2;
    println!("{} {}", references[0], value);
}
