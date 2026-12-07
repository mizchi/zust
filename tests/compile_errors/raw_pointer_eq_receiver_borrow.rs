fn main() {
    let values = [1u8, 2];
    let mut first = values.as_ptr();
    let second = unsafe { first.add(1) };
    println!("{}", first.eq({ first = second; &second }));
}
