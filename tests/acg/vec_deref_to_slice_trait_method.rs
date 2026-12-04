trait Project { fn project(self) -> isize; }
impl Project for &[isize] { fn project(self) -> isize { self[0] } }
trait Classify { fn classify(self) -> u32; }
impl Classify for &[i32] { fn classify(self) -> u32 { 32 } }
impl Classify for &[isize] { fn classify(self) -> u32 { 64 } }
fn main() {
    let mut values = vec![1, 2];
    assert_eq!((&&values).project(), 1);
    assert_eq!((&mut values).project(), 1);
    assert_eq!(vec![1, 2].project(), 1);
    assert_eq!(vec![3i32].classify(), 32);
    assert_eq!(vec![5isize].classify(), 64);
}
