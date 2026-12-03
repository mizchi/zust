use std::ptr;
struct D(u8);
impl Drop for D { fn drop(&mut self) { println!("drop {}", self.0); } }
struct H<T> { v: Vec<T> }
impl<T> H<T> {
    fn zap(&mut self) {
        unsafe { ptr::drop_in_place(&mut self.v[..]); }
        unsafe { self.v.set_len(0); }
    }
    fn zap2(&mut self) {
        let a = &mut self.v[..];
        unsafe { ptr::drop_in_place(a); }
        unsafe { self.v.set_len(0); }
    }
}
fn main() {
    let mut v = vec![D(1), D(2)];
    {
        let a = &mut v[..];
        unsafe { ptr::drop_in_place(a); }
        unsafe { v.set_len(0); }
    }
    let mut h = H { v: vec![D(3)] };
    h.zap();
    let mut h = H { v: vec![D(4)] };
    h.zap2();
    println!("end");
}
