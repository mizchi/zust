struct NonCopy(u8);
trait Take<T> { fn take(self) -> T; }
impl Take<u8> for [NonCopy; 1] {
    fn take(self) -> u8 { self[0].0 }
}
fn take(r: &[NonCopy; 1]) -> u8 { r.take() }
fn main() { println!("{}", take(&[NonCopy(3)])); }
