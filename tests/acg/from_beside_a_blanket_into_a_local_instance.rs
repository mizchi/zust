// `impl<'l, T: Into<JObject<'l>>> From<T> for JValueOwned<'l>` beside `From<i8>` and `From<()>` (jni's jvalue.rs):
// JObject is the program's, with no `From<i8>` nor `From<()>`, so the blanket is for neither. The bound's type with
// its lifetime argument, `JObject<'l>`, is still that type (E0119 before)
pub struct JObject<'a>(&'a u8);

pub enum JValueOwned<'local> {
    Object(JObject<'local>),
    Byte(i8),
    Void,
}

impl<'local, T: Into<JObject<'local>>> From<T> for JValueOwned<'local> {
    fn from(other: T) -> Self {
        Self::Object(other.into())
    }
}

impl From<i8> for JValueOwned<'_> {
    fn from(other: i8) -> Self {
        Self::Byte(other)
    }
}

impl From<()> for JValueOwned<'_> {
    fn from(_: ()) -> Self {
        Self::Void
    }
}

impl<'a> From<&'a u8> for JObject<'a> {
    fn from(b: &'a u8) -> Self {
        JObject(b)
    }
}

fn main() {
    let byte = 9u8;
    let v: JValueOwned = ().into();
    let b: JValueOwned = 3i8.into();
    let o: JValueOwned = (&byte).into();
    let object = match o {
        JValueOwned::Object(JObject(x)) => *x,
        _ => 0,
    };
    println!("{} {} {}", matches!(v, JValueOwned::Void), matches!(b, JValueOwned::Byte(3)), object);
}
