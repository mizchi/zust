#[derive(Clone)]
struct Attribute<R>(R);

trait Reader {
    type Offset;
    fn offset(&self) -> Self::Offset;
}

impl Reader for &str {
    type Offset = usize;
    fn offset(&self) -> usize { self.len() }
}

struct Value<R: Reader, O = <R as Reader>::Offset>(R, O);

impl<R: Clone + Reader> Attribute<R> {
    fn value(&self) -> Value<R> {
        Value(self.0.clone(), self.0.offset())
    }
}

struct Cursor<R>(R);
impl<R: Clone> Cursor<R> {
    fn next(&mut self) -> Result<Attribute<R>, ()> {
        Ok(Attribute(self.0.clone()))
    }
}

fn read<R: Clone + Reader>(mut cursor: Cursor<R>) -> Result<Option<R>, ()> {
    let mut name = None;
    match cursor.next() {
        Ok(ref attr) => name = Some(attr.value().0),
        Err(err) => return Err(err),
    }
    Ok(name)
}

fn main() {
    let text = String::from("entry");
    assert_eq!(read(Cursor(text.as_str())), Ok(Some("entry")));
}
