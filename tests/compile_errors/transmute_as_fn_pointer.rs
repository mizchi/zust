fn main() {
    let f: unsafe fn(i64) -> i64 = std::mem::transmute;
    let _ = unsafe { f(1) };
}
