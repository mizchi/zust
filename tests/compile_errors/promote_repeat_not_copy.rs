#[derive(Debug)]
struct D(u64);
fn main() { let r: &[D; 2] = &[D(7); 2]; println!("{:?}", r); }
