struct S(u8);
impl S {
    fn get(&self) -> u8 {
        fn helper(x: u8) -> u8 {
            struct D(u8);
            impl D {
                fn result(&self) -> u8 {
                    fn add(y: u8) -> u8 { y + 1 }
                    add(self.0)
                }
            }
            D(x).result()
        }
        helper(self.0)
    }
}
fn other(x: u8) -> u8 {
    fn plus(v: u8) -> u8 {
        struct D(u8);
        fn add(y: u8) -> u8 { y + 2 }
        add(D(v).0)
    }
    plus(x)
}
macro_rules! wrap {
    () => { impl S { fn wrapped(&self) -> u8 { fn inner(x: u8) -> u8 { struct D(u8); D(x).0 } inner(self.0) } } };
}
wrap!();
fn main() { let s = S(4); println!("{} {} {}", s.get(), other(4), s.wrapped()); }
