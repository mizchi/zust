// Both variants dereference to str. TryFrom is implemented on the
// destination for the owned arguments before map_err converts the error.
struct Unique<'a>(&'a str);
struct WellKnown<'a>(&'a str);
impl<'a> std::ops::Deref for Unique<'a> {
    type Target = str;
    fn deref(&self) -> &str {
        self.0
    }
}
impl<'a> std::ops::Deref for WellKnown<'a> {
    type Target = str;
    fn deref(&self) -> &str {
        self.0
    }
}
enum Bus<'a> {
    Unique(Unique<'a>),
    WellKnown(WellKnown<'a>),
}
struct OwnedValue(usize);
#[derive(Debug)]
struct Error;
#[derive(Debug)]
struct Other;
impl From<Other> for Error {
    fn from(_: Other) -> Self {
        Error
    }
}
impl<'a> TryFrom<Unique<'a>> for OwnedValue {
    type Error = Other;
    fn try_from(n: Unique<'a>) -> Result<Self, Other> {
        Ok(OwnedValue(n.0.len()))
    }
}
impl<'a> TryFrom<WellKnown<'a>> for OwnedValue {
    type Error = Other;
    fn try_from(n: WellKnown<'a>) -> Result<Self, Other> {
        Ok(OwnedValue(n.0.len() + 1))
    }
}
impl TryFrom<Bus<'static>> for OwnedValue {
    type Error = Error;
    fn try_from(name: Bus<'static>) -> Result<Self, Error> {
        match name {
            Bus::Unique(n) => n.try_into(),
            Bus::WellKnown(n) => n.try_into(),
        }
        .map_err(Into::into)
    }
}
fn main() {
    let a = OwnedValue::try_from(Bus::Unique(Unique("abc"))).unwrap();
    let b = OwnedValue::try_from(Bus::WellKnown(WellKnown("abc"))).unwrap();
    println!("{} {}", a.0, b.0);
}
