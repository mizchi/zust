// Both method names borrow the dereferenced str place. The program provides as_mut itself.
trait Len { fn my_len(&self) -> usize; }
impl Len for str { fn my_len(&self) -> usize { self.len() } }
trait ByStr { fn as_mut(&self) -> usize; }
impl ByStr for str { fn as_mut(&self) -> usize { self.len() } }

fn main() {
    let s: &str = "abc";
    println!("{} {} {}", (*s).my_len(), s.my_len(), (*s).as_mut());
}
