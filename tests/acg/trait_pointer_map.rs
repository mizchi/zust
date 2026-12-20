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
fn main() {
    let a: Option<&Object> = None;
    let p = a.map(|x| x.as_ptr()).unwrap_or(ptr::null_mut());
    println!("{}", p.is_null());
}
