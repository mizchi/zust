trait Action<T> {
    unsafe fn run(value: *mut T);
}
struct Add;
impl Action<u32> for Add {
    unsafe fn run(value: *mut u32) {
        unsafe { *value += 7; }
    }
}
impl Action<u16> for Add {
    unsafe fn run(value: *mut u16) {
        unsafe { *value += 13; }
    }
}
fn action<T, F: Action<T>>() -> unsafe fn(*mut T) {
    F::run
}
fn main() {
    let call = action::<u32, Add>();
    let mut x = 12;
    unsafe { call(&mut x); }
    let call_short = action::<u16, Add>();
    let mut y = 12;
    unsafe { call_short(&mut y); }
    println!("{x} {y}");
}
