use std::ptr::NonNull;

fn main() {
    let mut data = [31u16, 32, 33];
    let pointer = NonNull::new(data.as_mut_ptr()).unwrap();
    let mut slice = NonNull::slice_from_raw_parts(pointer, data.len());
    let empty = NonNull::<[u16]>::slice_from_raw_parts(pointer, 0);
    println!("{} {}", slice.len(), empty.len());
    unsafe { slice.as_mut()[1] = 37; }
    println!("{:?}", data);
}
