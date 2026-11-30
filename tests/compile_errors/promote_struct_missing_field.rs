struct S { x: &'static u8, y: u8 }
fn main() { let r = &S { x: &1u8 }; println!("{} {}", r.x, r.y); }
