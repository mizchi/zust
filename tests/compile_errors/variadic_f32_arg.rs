unsafe extern "C" {
    fn syscall(num: i64, ...) -> i64;
}
fn main() {
    let x: f32 = 1.5;
    let _ = unsafe { syscall(39, x) };
}
