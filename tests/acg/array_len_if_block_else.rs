// an array length that is an `if` whose `else` block has statements
const FLAG: bool = false;
struct S { a: [u8; if FLAG { 3 } else { let n = 2; n + 1 }] }
fn main() { let s = S { a: [0; 3] }; println!("{}", s.a.len()); }
