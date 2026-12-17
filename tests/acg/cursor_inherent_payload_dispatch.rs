use std::io::Cursor;

trait Name {
    fn name(&mut self) -> &'static str;
}

struct Value;
impl Name for Value {
    fn name(&mut self) -> &'static str { "value" }
}
impl<T: Name + ?Sized> Name for &mut T {
    fn name(&mut self) -> &'static str { "reference" }
}

#[allow(dead_code)]
fn opaque(value: &mut Value) -> impl Name + '_ { value }

struct Writer<Tag> {
    cursor: Cursor<Value>,
    _tag: Tag,
}

impl<Tag> Writer<Tag> {
    fn describe(&mut self) -> &'static str {
        self.cursor.get_mut().name()
    }
}

fn main() {
    let mut writer = Writer { cursor: Cursor::new(Value), _tag: () };
    assert_eq!(writer.describe(), "value");
}
