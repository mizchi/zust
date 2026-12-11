// Preserve a custom ToOwned type for both Cow variants and operations.
use std::borrow::{Borrow, Cow};

#[repr(transparent)]
struct BorrowedBytes([u8]);

impl BorrowedBytes {
    fn view(bytes: &[u8]) -> &BorrowedBytes {
        unsafe { &*(bytes as *const [u8] as *const BorrowedBytes) }
    }
}

struct OwnedBytes(Vec<u8>);

impl Borrow<BorrowedBytes> for OwnedBytes {
    fn borrow(&self) -> &BorrowedBytes {
        BorrowedBytes::view(&self.0)
    }
}

impl ToOwned for BorrowedBytes {
    type Owned = OwnedBytes;

    fn to_owned(&self) -> OwnedBytes {
        OwnedBytes(self.0.to_vec())
    }
}

struct Packet<'a> {
    bytes: Cow<'a, BorrowedBytes>,
}

fn lift(value: Cow<'_, [u8]>) -> Packet<'_> {
    let bytes = match value {
        Cow::Borrowed(bytes) => Cow::Borrowed(BorrowedBytes::view(bytes)),
        Cow::Owned(bytes) => Cow::Owned(OwnedBytes(bytes)),
    };
    Packet { bytes }
}

fn head(bytes: &BorrowedBytes) -> u8 {
    bytes.0[0]
}

fn main() {
    let mut borrowed = lift(Cow::Borrowed(&[17u8][..])).bytes;
    assert_eq!(head(&borrowed), 17);
    assert_eq!(borrowed.clone().into_owned().0[0], 17);
    borrowed.to_mut().0[0] = 23;
    assert_eq!(head(&borrowed), 23);

    let owned = lift(Cow::Owned(vec![29])).bytes;
    assert_eq!(head(&owned), 29);
    match owned {
        Cow::Owned(bytes) => assert_eq!(bytes.0[0], 29),
        Cow::Borrowed(_) => panic!("owned payload lost"),
    }
}
