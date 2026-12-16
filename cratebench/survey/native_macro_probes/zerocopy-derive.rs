use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

#[repr(C)]
#[derive(FromBytes, IntoBytes, KnownLayout, Immutable)]
struct Header {
    kind: [u8; 2],
    payload_length_bytes: u16,
}

#[repr(align(2))]
struct Aligned([u8; 4]);

fn main() {
    let bytes = Aligned([7, 42, 11, 20]);
    let header = Header::ref_from_bytes(&bytes.0).unwrap();
    assert_eq!(header.kind, [7, 42]);
    assert_eq!(header.payload_length_bytes.to_ne_bytes(), [11, 20]);
    assert!(std::ptr::eq(&header.kind[0], &bytes.0[0]));
}
