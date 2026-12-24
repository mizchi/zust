trait T {
    fn get(&self) -> u32;
}

struct S(u32);

impl T for S {
    fn get(&self) -> u32
    where
        Self: Copy,
    {
        self.0
    }
}

fn main() {
    println!("{}", S(3).get());
}
