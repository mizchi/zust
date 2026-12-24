#[derive(Debug)]
pub struct UnknownEnumValue(pub i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Label {
    Optional = 1,
    Required = 2,
}
impl ::core::default::Default for Label {
    fn default() -> Label {
        Label::Optional
    }
}
impl ::core::convert::From::<Label> for i32 {
    fn from(value: Label) -> i32 {
        value as i32
    }
}
impl ::core::convert::TryFrom::<i32> for Label {
    type Error = UnknownEnumValue;
    fn try_from(v: i32) -> ::core::result::Result<Label, UnknownEnumValue> {
        match v {
            1 => ::core::result::Result::Ok(Label::Optional),
            2 => ::core::result::Result::Ok(Label::Required),
            _ => ::core::result::Result::Err(UnknownEnumValue(v)),
        }
    }
}
fn main() {
    let o: Option<i32> = Some(1);
    let r = o.and_then(|x| { let result: Result<Label, _> = TryFrom::try_from(x); result.ok() });
    println!("{:?}", r);
}
