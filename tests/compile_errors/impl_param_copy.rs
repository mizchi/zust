trait T {
    fn get(&self) -> u32;
}

struct S<X>(X);

impl<X> T for S<X> {
    fn get(&self) -> u32
    where
        X: Copy,
    {
        7
    }
}

fn main() {
    let _ = S(1u8);
}
