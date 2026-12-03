use std::collections::HashMap;

struct A;
struct B;
trait Tag {}
impl Tag for HashMap<u8, u8, A> {}
impl Tag for HashMap<u8, u8, B> {}
fn main() {}
