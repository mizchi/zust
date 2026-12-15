#[repr(C)]
struct Return<T> {
    value: T,
}

unsafe fn read_return<T>(raw: *const ()) -> Return<T> {
    unsafe { core::ptr::read(raw as _) }
}

fn main() {
    let value = Return { value: 37u32 };
    let raw = &value as *const Return<u32> as *const ();
    let result: Return<u32> = unsafe { read_return(raw) };
    assert_eq!(result.value, 37);
}
