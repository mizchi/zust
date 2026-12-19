use prost::Message;

#[derive(prost_derive::Message)]
struct Entry {
    #[prost(uint32, tag = "1")]
    counter: u32,
}

fn main() {
    let entry = Entry { counter: 42 };
    let encoded = entry.encode_to_vec();
    assert_eq!(encoded.as_slice(), &[8u8, 42]);
    let decoded = Entry::decode(encoded.as_slice()).unwrap();
    assert_eq!(decoded.counter, 42);
}
