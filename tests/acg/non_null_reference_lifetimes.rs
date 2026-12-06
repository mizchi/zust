use std::ptr::NonNull;
struct RawSlice<T>(NonNull<[T]>);
unsafe fn shared<'a, T>(owner: &RawSlice<T>) -> &'a [T] { unsafe { owner.0.as_ref() } }
unsafe fn unique<'a, T>(owner: &mut RawSlice<T>) -> &'a mut [T] { unsafe { owner.0.as_mut() } }
fn main() {
    let mut array = [31, 32];
    let values = {
        let owner = RawSlice(NonNull::from(&mut array[..]));
        unsafe { shared(&owner) }
    };
    println!("{}", values[0]);
    let values = {
        let mut owner = RawSlice(NonNull::from(&mut array[..]));
        unsafe { unique(&mut owner) }
    };
    values[1] += 1;
    println!("{}", array[1]);
}
