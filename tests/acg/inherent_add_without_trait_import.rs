#[derive(Clone, Copy)]
struct Set(u16);

impl Set {
    const fn add(&self, value: u8) -> Self {
        Self(self.0 + value as u16)
    }
}

impl std::ops::Add for Set {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self(self.0 + other.0)
    }
}

const BASE: &Set = &Set(1);
const TOTAL: &Set = &BASE.add(2).add(3);

fn main() {
    println!("{} {}", TOTAL.0, BASE.add(4).add(5).0);
}
