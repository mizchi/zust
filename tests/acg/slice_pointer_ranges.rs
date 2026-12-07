fn main() {
    let mut values = [3u16, 7, 11];
    let whole = values.as_ptr_range();
    let whole_len = unsafe { whole.end.offset_from(whole.start) };
    let part = values[1..].as_mut_ptr_range();
    let part_len = unsafe { part.end.offset_from(part.start) };
    unsafe { *part.start = 9; }

    let empty = values[..0].as_ptr_range();
    let units = [(); 4].as_ptr_range();
    let owned = vec![1u8, 2, 3, 4];
    let vector = owned.as_ptr_range();
    println!(
        "{} {} {} {} {}",
        whole_len,
        part_len,
        empty.start == empty.end,
        units.start == units.end,
        unsafe { vector.end.offset_from(vector.start) },
    );
    println!("{}", values[1]);
}
