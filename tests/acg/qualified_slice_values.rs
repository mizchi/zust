// der 0.8.3 (feature alloc) `src/asn1/bit_string.rs:530`: `bit_string.as_bytes().map(<[u8]>::to_vec)`.
fn main() {
    let bytes: &[u8] = &[1, 2];
    let v: Option<Vec<u8>> = Some(bytes).map(<[u8]>::to_vec);
    let len = <[u8]>::len;
    println!("{:?} {}", v, len(&[1u8, 2, 3]));

    let first = <[u8]>::first;
    let empty = <[u8]>::is_empty;
    let owned = <[u8]>::to_owned;
    println!("{:?} {} {:?}", first(bytes), empty(bytes), owned(bytes));
    let len = <str>::len;
    let upper = <str>::to_uppercase;
    println!("{} {}", len("abc"), upper("hello"));
}
