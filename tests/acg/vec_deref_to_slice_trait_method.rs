trait Project { fn project(self) -> isize; }
impl Project for &[isize] { fn project(self) -> isize { self[0] } }
fn main() {
    let mut values = vec![1, 2];
    assert_eq!((&&values).project(), 1);
    assert_eq!((&mut values).project(), 1);
    assert_eq!(vec![1, 2].project(), 1);
}
