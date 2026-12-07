use std::marker::PhantomPinned;
use std::pin::Pin;

struct Data { value: u8, pin: PhantomPinned }
struct Reader { input: Pin<Box<Data>> }
impl Reader {
    fn data(&self) -> &Data { &self.input }
}
fn read(value: &Data) -> u8 { value.value }
fn main() {
    let reader = Reader { input: Box::pin(Data { value: 41, pin: PhantomPinned }) };
    let direct: &Data = &reader.input;
    println!("{} {} {}", reader.data().value, direct.value, read(&reader.input));
    let raw = [4u8, 7, 13];
    let p = Pin::new(&raw[..]);
    let v: &[u8] = &p;
    println!("{:?}", v);
}
