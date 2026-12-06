fn take<'a>(input: &mut &'a [u8], length: usize) -> &'a [u8] {
    let (bytes, remainder) = if length < input.len() {
        input.split_at(length)
    } else {
        (*input, [].as_ref())
    };
    *input = remainder;
    bytes
}
fn from_empty_first(input: &[i64], empty: bool) -> &[i64] {
    let result = if empty { [].as_ref() } else { input };
    result
}
fn main() {
    let mut input = &b"abc"[..];
    println!("{:?}", take(&mut input, 2));
    println!("{:?} {}", take(&mut input, 4), input.len());
    println!("{:?} {:?}", from_empty_first(&[42], true), from_empty_first(&[42], false));
}
