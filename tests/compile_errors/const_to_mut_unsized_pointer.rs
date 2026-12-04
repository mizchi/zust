struct Holder<T: ?Sized>(T);
fn cast(pointer: *const Holder<[u8; 2]>) -> *mut Holder<[u8]> {
    pointer as *mut Holder<[u8]>
}
fn main() { let _ = cast(&Holder([0u8; 2])); }
