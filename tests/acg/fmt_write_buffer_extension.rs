mod output {
    use std::io::Write;
    pub fn write_bytes(buf: &mut Vec<u8>, value: &[u8]) {
        buf.write_all(value).unwrap();
    }
}

mod coding {
    pub trait Buffer {
        fn put(&mut self, n: u8);
    }

    impl Buffer for Vec<u8> {
        fn put(&mut self, n: u8) { self.push(n); }
    }

    pub trait Encode {
        fn encode<B: Buffer>(&self, dst: &mut B);
    }

    pub trait BufferExt {
        fn write<E: Encode>(&mut self, value: E);
    }

    impl<B: Buffer> BufferExt for B {
        fn write<E: Encode>(&mut self, value: E) {
            value.encode(self);
        }
    }
}

mod frame {
    use std::fmt::{self, Write};
    use crate::coding::{Buffer, BufferExt, Encode};

    struct Frame(u8);

    impl Encode for Frame {
        fn encode<B: Buffer>(&self, dst: &mut B) { dst.put(self.0); }
    }

    pub fn encode(output: &mut Vec<u8>) { output.write(Frame(7)); }
    pub fn describe() -> String {
        let mut s = String::new();
        fmt::write(&mut s, format_args!("frame")).unwrap();
        s.write_str(":").unwrap();
        s
    }
}

fn main() {
    let mut dst = Vec::new();
    output::write_bytes(&mut dst, &[2]);
    frame::encode(&mut dst);
    assert_eq!(dst, [2, 7]);
    assert_eq!(frame::describe(), "frame:");
}
