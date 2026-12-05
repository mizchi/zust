fn main() {
    let mut values = [10u32, 20, 30];
    let data = values.as_mut_ptr();
    let second = data.map_addr(|address| address + size_of::<u32>());
    unsafe { *second.as_mut_unchecked() += 3 };
    let first = second.with_addr(data.addr());
    println!("{} {}", unsafe { *first.as_ref_unchecked() }, unsafe {
        *second.as_ref_unchecked()
    });

    let pair = &mut values[..2] as *mut [u32];
    let right = pair.map_addr(|address| address + size_of::<u32>());
    println!("{} {:?}", right.len(), unsafe { right.as_ref_unchecked() });
    let left = right.with_addr(data.addr());
    println!("{} {:?}", left.addr() == data.addr(), unsafe {
        left.as_ref_unchecked()
    });

    let read_only = data as *const u32;
    let bytes = String::from("owned");
    let mapped = read_only.map_addr(move |address| {
        drop(bytes);
        address
    });
    println!("{}", unsafe { *mapped.as_ref_unchecked() });
}
