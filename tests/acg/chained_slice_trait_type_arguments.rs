trait Cast {
    fn slice<T>(&self) -> &[T];
}

impl Cast for [u32] {
    fn slice<T>(&self) -> &[T] {
        &[]
    }
}

trait Count {
    fn count(&self) -> u8;
}

impl Count for [u16] {
    fn count(&self) -> u8 { 16 }
}

impl Count for [u8] {
    fn count(&self) -> u8 { 8 }
}

fn main() {
    let input: &[u32] = &[];
    println!("{} {}", input.slice::<u16>().count(), input.slice::<u8>().count());
}
