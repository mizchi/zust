// An enum parameter whose default has brackets hides no variant: `A(R)` declares one, beside another enum's `A`.
mod m {
    pub enum File<'d, R = &'d [u8]> {
        A(R),
        B(&'d [u8]),
    }
    impl<'d> File<'d> {
        pub fn len(&self) -> usize {
            match self {
                File::A(d) => d.len(),
                File::B(d) => d.len() + 10,
            }
        }
    }
    pub enum Kind {
        A(u8),
        B(u8),
    }
    pub fn kind() -> usize {
        [Kind::A(1), Kind::B(2)]
            .iter()
            .map(|k| match k {
                Kind::A(n) => *n as usize,
                Kind::B(n) => 10 * *n as usize,
            })
            .sum()
    }
    pub fn make(d: &[u8]) -> File<'_> {
        if d.is_empty() {
            File::B(d)
        } else {
            File::A(d)
        }
    }
}
fn main() {
    println!("{} {} {}", m::kind(), m::make(b"ab").len(), m::make(b"").len());
}
