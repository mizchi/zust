fn allocate(count: usize) -> *mut u8 {
    Box::into_raw((0..count).map(|index| (index + 1) as u8).collect()) as *mut u8
}

fn main() {
    let count = 4;
    let array = allocate(count);
    let slice = unsafe { std::slice::from_raw_parts_mut(array, count) };
    let mut array = unsafe { Box::from_raw(slice) };
    array[3] += 1;
    println!("{} {} {}", array.len(), array[0], array[3]);
}
