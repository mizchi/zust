// Two modules each declare a private trait of the same name, implemented for the same type with methods of the
// same names: a call takes the trait in scope where it is (lzma-rust2's ppmd7 / ppmd8 `Records`)
pub struct Memory<B> {
    bytes: B,
}

pub struct M<B>(B);

mod ppmd7 {
    use super::{Memory, M};

    trait Records {
        fn stamp(&self, at: usize) -> u16;
        fn set_stamp(&mut self, at: usize, v: u16);
    }

    impl<B: AsRef<[u8]> + AsMut<[u8]>> Records for Memory<B> {
        fn stamp(&self, at: usize) -> u16 {
            let b = self.bytes.as_ref();
            u16::from_le_bytes([b[at], b[at + 1]])
        }
        fn set_stamp(&mut self, at: usize, v: u16) {
            self.bytes.as_mut()[at..at + 2].copy_from_slice(&v.to_le_bytes());
        }
    }

    pub fn run<B: AsRef<[u8]> + AsMut<[u8]>>(m: &mut Memory<B>) -> u16 {
        m.set_stamp(0, 0xfffe);
        if m.stamp(0) != 0xffff { m.stamp(0) + 1 } else { 0 }
    }

    trait Small {
        fn get(&self) -> u16;
    }
    impl<B: Copy + Into<u32>> Small for M<B> {
        fn get(&self) -> u16 {
            self.0.into() as u16
        }
    }
    pub fn small(m: &M<u32>) -> u16 {
        m.get() + 1
    }
}

mod ppmd8 {
    use super::{Memory, M};

    trait Records {
        fn stamp(&self, at: usize) -> u32;
        fn set_stamp(&mut self, at: usize, v: u32);
    }

    impl<B: AsRef<[u8]> + AsMut<[u8]>> Records for Memory<B> {
        fn stamp(&self, at: usize) -> u32 {
            let b = self.bytes.as_ref();
            u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
        }
        fn set_stamp(&mut self, at: usize, v: u32) {
            self.bytes.as_mut()[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
    }

    const EMPTY: u32 = 0xffff_ffff;

    pub fn run<B: AsRef<[u8]> + AsMut<[u8]>>(m: &mut Memory<B>) -> u32 {
        m.set_stamp(4, 70000);
        let mut n = 0;
        while m.stamp(4) != EMPTY && n < 3 {
            n += 1;
        }
        m.stamp(4) + n
    }

    trait Small {
        fn get(&self) -> u32;
    }
    impl<B: Copy + Into<u32>> Small for M<B> {
        fn get(&self) -> u32 {
            self.0.into() * 2
        }
    }
    pub fn small(m: &M<u32>) -> u32 {
        let mut n = 0;
        while m.get() != 7 && n < 3 {
            n += 1;
        }
        m.get() + n
    }
}

fn main() {
    let mut m = Memory { bytes: vec![0u8; 8] };
    println!("{}", ppmd7::run(&mut m));
    println!("{}", ppmd8::run(&mut m));
    println!("{:?}", m.bytes);
    let s = M(70000u32);
    println!("{} {}", ppmd7::small(&s), ppmd8::small(&s));
}
