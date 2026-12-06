use std::str::FromStr;

#[derive(Debug)]
struct BadInput;
struct Parsed(u8);

impl TryFrom<&[u8]> for Parsed {
    type Error = BadInput;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        bytes.first().copied().map(Parsed).ok_or(BadInput)
    }
}

impl TryFrom<&str> for Parsed {
    type Error = BadInput;

    fn try_from(text: &str) -> Result<Self, Self::Error> {
        TryFrom::try_from(text.as_bytes())
    }
}

impl FromStr for Parsed {
    type Err = BadInput;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        TryFrom::try_from(text)
    }
}

struct Other(u8);

impl TryFrom<&[u8]> for Other {
    type Error = ();

    fn try_from(_: &[u8]) -> Result<Self, Self::Error> {
        Ok(Self(13))
    }
}

fn main() {
    let value: Parsed = "rust".parse().unwrap();
    let source: &[u8] = b"other";
    let other: Result<Other, ()> = std::convert::TryFrom::try_from(source);
    println!("{} {}", value.0, other.unwrap().0);
}
