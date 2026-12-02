struct S([u8; 1]);
impl S { fn deref(&self) -> &[u8] { &self.0 } }
fn main() { let s = S([5]); println!("{}", (*s).len()); }
