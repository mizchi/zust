struct Field(u8);
struct Source(u8);

impl From<&Source> for (Field, Option<u8>) {
    fn from(value: &Source) -> Self {
        (Field(value.0), Some(value.0 + 1))
    }
}

fn main() {
    let (Field(number), tail) = <(Field, Option<u8>)>::from(&Source(8));
    let mapped = Some(3).map(Field).unwrap();
    println!("{} {} {}", number, tail.unwrap(), mapped.0);
}
