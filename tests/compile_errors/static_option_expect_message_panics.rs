const fn message() -> &'static str { panic!("boom") }
static VALUE: [u8; 1] = Some([7u8]).expect(message());
fn main() { println!("{:?}", VALUE); }
