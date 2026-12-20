use std::ptr;
enum Raw {}
struct Object([u8; 0]);
trait AsRaw {
    type CType;
    fn as_ptr(&self) -> *mut Self::CType {
        self as *const Self as *mut Self::CType
    }
}
impl AsRaw for Object {
    type CType = Raw;
}
struct Buffer(Vec<u8>);
impl std::ops::Deref for Buffer {
    type Target = [u8];
    fn deref(&self) -> &[u8] { &self.0 }
}
impl Buffer {
    fn read(&mut self, begin: usize) -> u8 {
        assert!(begin < self.len());
        let src = unsafe { self.as_ptr().add(begin) };
        unsafe { *src }
    }
}
fn main() {
    let a: Option<&Object> = None;
    let p = a.map(|x| x.as_ptr()).unwrap_or(ptr::null_mut());
    println!("{}", p.is_null());
    assert_eq!(Buffer(vec![1, 42]).read(1), 42);
}
