trait Read<T> {
    fn read(&self, value: T) -> u32;
}

struct Reader;

impl Read<u8> for Reader {
    fn read(&self, value: u8) -> u32 {
        20 + value as u32
    }
}

impl Read<u16> for Reader {
    fn read(&self, value: u16) -> u32 {
        40 + value as u32
    }
}

fn by_method<T>(reader: &dyn Read<T>, value: T) -> u32 {
    reader.read(value)
}

fn by_trait<T>(reader: &dyn Read<T>, value: T) -> u32 {
    Read::read(reader, value)
}

trait Marker<T> {}
impl<T> Marker<T> for Reader {}
struct Other;
impl<T> Marker<T> for Other {}

fn from_result<T: Default>(_: &dyn Marker<T>) -> T {
    T::default()
}

fn take<T>(_: &dyn Marker<T>, value: T) -> T {
    value
}

fn from_branches(flag: bool) -> u8 {
    take(if flag { &Reader } else { &Other }, 5u8)
}

fn main() {
    assert_eq!(by_method(&Reader, 3u8), 23);
    assert_eq!(by_method(&Reader, 5u16), 45);
    assert_eq!(by_trait(&Reader, 4u8), 24);
    let value: u8 = from_result(&Reader);
    assert_eq!(value, 0);
    assert_eq!(from_branches(true), 5);
    assert_eq!(from_branches(false), 5);
}
