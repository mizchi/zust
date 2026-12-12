use std::io::Write;
trait Buffer {
    fn put(&mut self, value: u8);
}

struct Code(u8);
trait Encode {
    fn encode<B: Buffer>(&self, buf: &mut B);
}

impl Encode for Code {
    fn encode<B: Buffer>(&self, buf: &mut B) {
        buf.put(self.0);
    }
}

trait BufferExt {
    fn write<T: Encode>(&mut self, value: T);
}

impl<B: Buffer> BufferExt for B {
    fn write<T: Encode>(&mut self, value: T) {
        value.encode(self);
    }
}

impl Buffer for Vec<u8> {
    fn put(&mut self, value: u8) {
        self.push(value);
    }
}

fn write_code<W: Buffer>(out: &mut W) {
    out.write(Code(5));
}

fn write_bytes<W: Buffer + Write>(out: &mut W) {
    assert_eq!(out.write(&[8]).unwrap(), 1);
}

fn main() {
    let mut bytes = Vec::<u8>::new();
    write_code(&mut bytes);
    write_bytes(&mut bytes);
    assert_eq!(bytes, [5, 8]);
}
