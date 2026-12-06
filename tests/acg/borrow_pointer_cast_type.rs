unsafe fn read<T>(src: *const T) -> u32 {
    let pointer: &u32;
    pointer = unsafe { &*(src as *const _ as *const _) };
    *pointer
}

unsafe fn increment<T>(src: *mut T) -> u32 {
    let pointer: &mut u32 = unsafe { &mut *(src as *mut _) };
    *pointer += 1;
    *pointer
}

fn main() {
    let mut value = 42i32;
    let read = unsafe { read(&value) };
    let incremented = unsafe { increment(&mut value) };
    println!("{read} {incremented} {value}");
}
