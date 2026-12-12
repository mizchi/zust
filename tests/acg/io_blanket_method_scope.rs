mod std_writer {
    pub fn write_bytes(bytes: &mut Vec<u8>) -> usize {
        use std::io::Write as _;
        bytes.write(&[7]).unwrap()
    }
}

mod extension {
    pub struct Code(pub u8);

    pub trait Buffer {
        fn put(&mut self, byte: u8);
    }

    pub trait BufferExt {
        fn write(&mut self, code: Code) -> u8;
    }

    impl<B: Buffer> BufferExt for B {
        fn write(&mut self, code: Code) -> u8 {
            self.put(code.0);
            code.0
        }
    }

    impl Buffer for Vec<u8> {
        fn put(&mut self, byte: u8) {
            self.push(byte);
        }
    }
}

use extension::{BufferExt, Code};

fn write_code(bytes: &mut Vec<u8>) -> u8 {
    bytes.write(Code(5))
}

fn main() {
    let mut bytes = Vec::<u8>::new();
    assert_eq!(write_code(&mut bytes), 5);
    let code = bytes.write(Code(6));
    assert_eq!(code, 6);
    assert_eq!(std_writer::write_bytes(&mut bytes), 1);
    assert_eq!(std::io::Write::write(&mut bytes, &[8]).unwrap(), 1);
    assert_eq!(bytes, [5, 6, 7, 8]);
}
