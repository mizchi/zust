const DATA: [u8; 2] = [7, 11];
static VALUE: u8 = unsafe { *DATA.as_ptr().add(2) };
fn main() { println!("{}", VALUE); }
