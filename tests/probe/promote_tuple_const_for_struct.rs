// A tuple constant, or a tuple literal, where zustc expects the struct of an `impl PartialOrd<(i32, i32)> for Ver`
// (#433): promoted as main does, not rejected by its declared type
use std::cmp::Ordering;
#[derive(PartialEq, Debug)]
struct Ver(i32, i32);
impl PartialEq<(i32, i32)> for Ver { fn eq(&self, o: &(i32, i32)) -> bool { self.0 == o.0 && self.1 == o.1 } }
impl PartialOrd<(i32, i32)> for Ver { fn partial_cmp(&self, o: &(i32, i32)) -> Option<Ordering> { (self.0, self.1).partial_cmp(o) } }
const T: (i32, i32) = (1, 4);
fn main() {
    let r = Ver(1, 3);
    println!("{:?} {:?} {}", r.partial_cmp(&(1, 4)), r.partial_cmp(&T), r == (1, 3));
}
