unsafe extern "C" {
    fn sum(count: i32, ...) -> i32;
}

fn through_pointer(f: unsafe extern "C" fn(i32, ...) -> i32) -> i32 {
    unsafe { f(2, 3i32, 4i32) }
}

#[unsafe(no_mangle)]
pub extern "C" fn check() -> i32 {
    let value = 6i32;
    unsafe {
        through_pointer(sum)
            + sum(4, 1i32, 2i64, 3.5f64, &value as *const i32)
            + sum(0)
    }
}

fn main() {
    println!("{}", check());
}
