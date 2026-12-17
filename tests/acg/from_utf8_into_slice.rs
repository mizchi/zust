fn decode(bytes: &[u8]) -> String {
    String::from_utf8(bytes.into()).unwrap()
}

fn main() {
    println!("{}", decode("hé🙂".as_bytes()));
}
