use std::ptr::replace as ptr_replace;

mod ptr {
    pub fn replace(value: i32) -> i32 {
        value + 2
    }
}

fn main() {
    let mut data = String::from("first");
    let address = &raw mut data;
    let first = unsafe { core::ptr::replace(address, String::from("second")) };
    let second = unsafe { ptr_replace(address, String::from("third")) };
    println!("{first} {second} {data} {}", ptr::replace(40));
}
