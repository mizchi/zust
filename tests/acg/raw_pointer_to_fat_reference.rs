use std::mem::ManuallyDrop;

fn copy_value<T>(value: ManuallyDrop<T>) -> T {
    unsafe { std::ptr::read(&*value) }
}

fn main() {
    let mut data = [5u8, 8];
    let borrowed = ManuallyDrop::new(&mut data[..]);
    let slice = copy_value(borrowed);
    slice[1] = 42;
    println!("{} {}", data[0], data[1]);
}
