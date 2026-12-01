static X: u8 = 1;
fn get() -> &'static u8 { &X }
fn bad() -> &'static mut &'static u8 {
    match get() {
        ref mut r => r,
    }
}
fn main() { let _ = bad(); }
