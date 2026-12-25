use std::mem::{size_of, MaybeUninit};
use std::ptr::NonNull;
struct Error(NonNull<u8>);
struct Wrapped(Error);
fn main() {
    println!(
        "{} {} {} {} {}",
        size_of::<Option<NonNull<u8>>>(),
        size_of::<Result<(), Wrapped>>(),
        size_of::<Option<MaybeUninit<NonNull<u8>>>>(),
        size_of::<Option<*mut u8>>(),
        size_of::<Option<Option<NonNull<u8>>>>()
    );
    let mut byte = 3u8;
    for fail in [true, false] {
        let r: Result<(), Wrapped> = if fail {
            Err(Wrapped(Error(NonNull::from(&mut byte))))
        } else {
            Ok(())
        };
        match r {
            Err(Wrapped(Error(ptr))) => println!("{}", unsafe { *ptr.as_ptr() }),
            Ok(()) => println!("ok"),
        }
    }
}
