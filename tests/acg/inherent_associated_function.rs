use std::{ptr::NonNull, sync::Arc};

struct First(u32);
struct Other<T>(T);

trait Link {
    type Target;
    unsafe fn from_raw(ptr: NonNull<Self::Target>) -> Self;
}

impl Link for Arc<First> {
    type Target = First;

    unsafe fn from_raw(ptr: NonNull<First>) -> Self {
        unsafe { Arc::from_raw(ptr.as_ptr() as *const _) }
    }
}

fn recover<T: Copy>(ptr: *const Other<T>) -> T {
    let value = unsafe { Arc::from_raw(ptr) };
    value.0
}

fn main() {
    let first = Arc::into_raw(Arc::new(First(42))).cast_mut();
    let first = unsafe { <Arc<First> as Link>::from_raw(NonNull::new(first).unwrap()) };
    let other = Arc::into_raw(Arc::new(Other(8u8)));
    let explicit = Arc::into_raw(Arc::new(Other(9u8)));
    let explicit = unsafe { Arc::<Other<u8>>::from_raw(explicit) };
    println!("{} {} {}", first.0, recover(other), explicit.0);
}
