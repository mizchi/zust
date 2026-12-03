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

fn main() {
    assert_eq!(by_method(&Reader, 3u8), 23);
    assert_eq!(by_method(&Reader, 5u16), 45);
    assert_eq!(by_trait(&Reader, 4u8), 24);
}
