const fn message() -> &'static str { "none here" }
const fn make() -> Option<[u8; 1]> { None }
static VALUE: [u8; 1] = make().expect(message());
fn main() { println!("{:?}", VALUE); }
