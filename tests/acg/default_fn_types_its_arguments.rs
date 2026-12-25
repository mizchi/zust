// A trait's default fn without `self`, called through a type whose impl leaves it out (object's
// `xcoff::FileHeader64::parse(data, &mut offset)`): its parameters give the arguments' types.
mod raw {
    pub mod header {
        #[derive(Debug)]
        pub struct Header64(pub u8);
    }
}

trait FileHeader: Sized {
    type Word: Default + std::fmt::Debug;
    fn make(first: u8) -> Self;
    fn parse(data: &[u8], offset: &mut u64) -> Option<Self> {
        let first = *data.get(*offset as usize)?;
        *offset += 1;
        Some(Self::make(first))
    }
    fn skip(offset: &mut u64, by: Self::Word) -> Self::Word {
        *offset += 4;
        by
    }
}

impl FileHeader for raw::header::Header64 {
    type Word = u16;
    fn make(first: u8) -> Self {
        raw::header::Header64(first)
    }
}

struct Plain(u8);

impl Plain {
    fn parse(data: &[u8], offset: &mut u16) -> usize {
        *offset += 2;
        data.len()
    }
}

impl FileHeader for Plain {
    type Word = u32;
    fn make(first: u8) -> Self {
        Plain(first)
    }
}

trait Pair<U> {
    fn pair<T>(count: &mut u64, u: U, t: T) -> (U, T) {
        *count += 1;
        (u, t)
    }
}

impl Pair<u8> for Plain {}

fn read(data: &[u8]) -> Option<u8> {
    let mut offset = 0;
    let Some(header) = raw::header::Header64::parse(data, &mut offset) else { return None };
    let by = 7;
    raw::header::Header64::skip(&mut offset, by);
    println!("{header:?} {offset} {}", size_of_val(&by));
    Some(header.0)
}

fn main() {
    println!("{:?} {:?}", read(&[3, 4]), read(&[]));
    use raw::header::Header64;
    let mut offset = 1;
    let a = Header64::parse(&[5, 6], &mut offset).unwrap();
    let b = <Header64>::parse(&[5, 6, 8], &mut offset).unwrap();
    println!("{} {} {offset}", a.0, b.0);
    // (the inherent fn of the name comes first, the trait's by its name)
    let mut small = 0;
    let len = Plain::parse(&[1, 2, 3], &mut small);
    let mut large = 0;
    let plain = <Plain as FileHeader>::parse(&[9], &mut large).unwrap();
    println!("{len} {} {} {}", plain.0, size_of_val(&small), size_of_val(&large));
    let mut count = 0;
    let (u, t) = Plain::pair::<u16>(&mut count, 1, 2);
    println!("{count} {} {}", size_of_val(&u), size_of_val(&t));
}
