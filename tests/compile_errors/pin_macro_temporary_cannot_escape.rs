fn escape() -> std::pin::Pin<&'static mut u32> {
    std::pin::pin!(42u32)
}
fn main() {
    let _ = escape();
}
