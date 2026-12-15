struct HeaderName;

impl PartialEq<str> for HeaderName {
    fn eq(&self, other: &str) -> bool {
        other == "content-length"
    }
}

impl PartialEq<&str> for HeaderName {
    fn eq(&self, other: &&str) -> bool {
        *other == "length" || *self == **other
    }
}

impl PartialEq<HeaderName> for str {
    fn eq(&self, other: &HeaderName) -> bool {
        *other == *self
    }
}

struct Bytes;

impl PartialEq<[u8]> for Bytes {
    fn eq(&self, other: &[u8]) -> bool {
        other == b"contents"
    }
}

impl PartialEq<&[u8]> for Bytes {
    fn eq(&self, other: &&[u8]) -> bool {
        *self == **other
    }
}

fn main() {
    let header = HeaderName;
    let name = "content-length";
    assert!(header == name);
    assert!(header != *"content-type");
    assert!(*name == header);
    assert!(header == "length");
    assert!(header != *"length");

    let contents: &[u8] = b"contents";
    assert!(Bytes == contents);
    assert!(Bytes == *contents);
}
