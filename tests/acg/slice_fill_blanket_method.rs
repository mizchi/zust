mod random {
    pub trait Source {
        fn generate(&self, out: &mut [u8]);
    }

    pub trait Fill {
        fn fill(&self, out: &mut [u8]);
    }

    impl<T: Source> Fill for T {
        fn fill(&self, out: &mut [u8]) {
            self.generate(out);
        }
    }
}

use random::{Fill, Source};

struct ByteSource;
impl Source for ByteSource {
    fn generate(&self, out: &mut [u8]) {
        for byte in out {
            *byte = 9;
        }
    }
}

fn main() {
    let mut bytes = [1u8; 6];
    let (prefix, suffix) = bytes.split_at_mut(4);
    ByteSource.fill(suffix);
    prefix[..2].fill(0);
    prefix[3..].fill(7);
    assert_eq!(bytes, [0, 0, 1, 7, 9, 9]);
    println!("ok");
}
