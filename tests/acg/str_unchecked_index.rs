use std::ops::Range;

fn pick(value: &str, range: Range<usize>) -> &str {
    unsafe { value.get_unchecked(range) }
}

fn main() {
    let mut text = String::from("aéz");
    println!("{}", pick(text.as_str(), 1..3));

    let prefix = unsafe { text.as_mut_str().get_unchecked_mut(..1) };
    unsafe { prefix.as_bytes_mut()[0] = b'X' };
    println!("{text}");
}
