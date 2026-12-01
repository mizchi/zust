fn cast_error<T>(result: Result<(), *mut T>) -> Result<(), *const T> {
    result.map_err(<*mut T>::cast_const)
}

fn main() {
    let mut value = 33u8;
    let ptr: *mut u8 = &mut value;
    let from_ref = <*const u8>::cast_mut(&value);
    let cast: fn(*const u8) -> *mut u8 = <*const u8>::cast_mut;
    let from_fn = cast(<*mut u8>::cast_const(ptr));
    let from_error = match cast_error(Err(ptr)) {
        Err(p) => p,
        Ok(()) => panic!("expected a pointer"),
    };
    println!("{} {} {}", unsafe { *from_ref }, unsafe { *from_fn }, unsafe { *from_error });

    let mut values = [33u8, 37];
    let slice: *mut [u8] = &mut values;
    let cast_slice: fn(*mut [u8]) -> *const [u8] = <*mut [u8]>::cast_const;
    let slice = <*const [u8]>::cast_mut(cast_slice(slice));
    let slice = unsafe { &*slice };
    println!("{} {}", slice.len(), slice[1]);
}
