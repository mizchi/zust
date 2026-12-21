// A method of a generic impl as a value through a module's type path with its type arguments, `m::D::<u8>::get`
// (png 0.18.1's reduced decoder): the impl's parameters from the written type
mod decoder {
    use std::io::{BufRead, Seek};
    pub struct Decoder<R: BufRead + Seek> {
        pub reader: R,
    }
    impl<R: BufRead + Seek> Decoder<R> {
        pub fn new(reader: R) -> Self { Decoder { reader } }
        pub fn pos(&mut self) -> u64 { self.reader.stream_position().unwrap() }
    }
}
mod m {
    pub struct D<R> {
        pub r: R,
    }
    impl<R: Clone> D<R> {
        pub fn get(&self) -> R { self.r.clone() }
    }
}

fn main() {
    let make = decoder::Decoder::<std::io::Cursor<Vec<u8>>>::new;
    let position = decoder::Decoder::<std::io::Cursor<Vec<u8>>>::pos;
    let mut d = make(std::io::Cursor::new(vec![1, 2, 3]));
    d.reader.set_position(2);
    println!("{}", position(&mut d));
    let get = m::D::<u8>::get;
    println!("{}", get(&m::D { r: 5 }));
}
