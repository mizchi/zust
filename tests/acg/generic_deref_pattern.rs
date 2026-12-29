trait Read {
    fn read(&self) -> Result<u8, ()>;
}

struct Slice(u8);

impl Slice {
    fn read(&self) -> u8 { 1 }
}

impl Read for Slice {
    fn read(&self) -> Result<u8, ()> { Ok(self.0) }
}

struct Record<R> { data: Option<R> }
struct View<'a, R>(&'a Record<R>);

impl<R> std::ops::Deref for View<'_, R> {
    type Target = Record<R>;
    fn deref(&self) -> &Self::Target { self.0 }
}

fn read<R: Read>(view: View<'_, R>) -> Result<u8, ()> {
    if let Some(ref data) = view.data {
        return Ok(data.read()?);
    }
    Err(())
}

fn borrowed<R: Read>(mut data: Option<R>) -> Result<u8, ()> {
    if let Some(ref mut item) = data {
        return Ok(item.read()?);
    }
    Err(())
}

struct Outer<'a, R> {
    data: Option<Slice>,
    record: &'a Record<R>,
}

impl<R> std::ops::Deref for Outer<'_, R> {
    type Target = Record<R>;
    fn deref(&self) -> &Self::Target { self.record }
}

fn shadowed<R: Read>(view: Outer<'_, R>) -> u8 {
    if let Some(ref data) = view.data { return data.read(); }
    0
}

fn main() {
    let record = Record { data: Some(Slice(42)) };
    assert_eq!(read(View(&record)), Ok(42));
    assert_eq!(record.data.as_ref().unwrap().read(), 1);
    assert_eq!(shadowed(Outer { data: Some(Slice(2)), record: &record }), 1);
    assert_eq!(borrowed(Some(Slice(21))), Ok(21));
}
