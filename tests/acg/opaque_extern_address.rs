#![allow(improper_ctypes_definitions, function_casts_as_integer)]
#[repr(C)]
struct Word(u32);
#[repr(C)]
struct ResultWords<T>(T, T, T, T);

unsafe extern "C-unwind" fn invoke<T>(_: Word, _: (), _: (), _: ()) -> ResultWords<T> {
    panic!("only the address is needed")
}

fn addresses<T>() -> (*const (), usize) {
    (invoke::<T> as *const (), invoke::<T> as usize)
}
fn main() {
    let (address, number) = addresses::<()>();
    assert!(!address.is_null());
    assert_eq!(address as usize, number);
    let (address, number) = addresses::<u64>();
    assert!(!address.is_null());
    assert_eq!(address as usize, number);
    println!("ok");
}
