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
pub struct T {
    pub label: i32,
}
impl T {
    pub fn label(&self) -> Label {
        ::core::convert::TryFrom::try_from(self.label).unwrap_or(Label::default())
    }
    pub fn set_label(&mut self, value: Label) {
        self.label = value as i32;
    }
}
fn main() {
    let mut t = T { label: 2 };
    println!("{:?}", t.label());
    t.set_label(Label::Optional);
    println!("{} {:?}", t.label, t.label());
    t.label = 7;
    println!("{:?}", t.label());
}
