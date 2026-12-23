trait X<T> { fn read(&self) -> T; }
struct S<T> { f: Box<dyn X<T>> }
struct F(u32);
impl X<isize> for F { fn read(&self) -> isize { self.0 as isize } }
impl Drop for F { fn drop(&mut self) { println!("drop {}", self.0); } }
fn main() {
    let _ = S { f: Box::new(F(1)) };
    let value = S { f: Box::new(F(2)) };
    println!("{}", value.f.read());
}
