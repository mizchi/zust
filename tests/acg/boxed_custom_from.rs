struct Writer(Vec<u8>);
struct Holder(Writer);
struct NamedWriter(Vec<u8>);

impl From<Writer> for Box<[u8]> {
    fn from(writer: Writer) -> Self { writer.0.into_boxed_slice() }
}

impl std::ops::Deref for Holder {
    type Target = Writer;
    fn deref(&self) -> &Writer { &self.0 }
}

impl From<Holder> for Box<[u8]> {
    fn from(_: Holder) -> Self { vec![7u8].into_boxed_slice() }
}

impl NamedWriter {
    fn into(self) -> Box<[u8]> { vec![11u8].into_boxed_slice() }
}
impl From<NamedWriter> for Box<[u8]> {
    fn from(writer: NamedWriter) -> Self { writer.0.into_boxed_slice() }
}

struct Buffer<T>(Vec<T>);

impl<T> From<Buffer<T>> for Box<[T]> {
    fn from(buffer: Buffer<T>) -> Self {
        buffer.0.into_boxed_slice()
    }
}

fn into_result(writer: Writer) -> Result<Box<[u8]>, ()> {
    Ok(writer.into())
}

fn main() {
    let generic: Box<[u16]> = Buffer(vec![23u16, 29]).into();
    assert_eq!(&*generic, &[23, 29]);
    let result = into_result(Writer(vec![31u8])).unwrap();
    assert_eq!(&*result, &[31]);
    let via_deref: Box<[u8]> = Holder(Writer(vec![1u8])).into();
    assert_eq!(&*via_deref, &[7]);
    let inherent: Box<[u8]> = NamedWriter(vec![1u8]).into();
    assert_eq!(&*inherent, &[11]);
    let explicit: Box<[u8]> = Into::into(NamedWriter(vec![13u8]));
    assert_eq!(&*explicit, &[13]);
    let from = Box::<[u8]>::from(Writer(vec![17u8]));
    assert_eq!(&*from, &[17]);
}
