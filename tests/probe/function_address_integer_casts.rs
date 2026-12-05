#![allow(function_casts_as_integer)]

fn example() {}
extern "C" fn native_example() {}

fn main() {
    let pointer: fn() = example;
    let native_pointer: extern "C" fn() = native_example;
    assert_eq!(example as i16, example as usize as i16);
    assert_eq!(pointer as u8, pointer as usize as u8);
    assert_eq!(pointer as i32, pointer as usize as i32);
    assert_eq!(pointer as u128, pointer as usize as u128);
    assert_eq!(native_pointer as i128, native_pointer as usize as i128);
}
