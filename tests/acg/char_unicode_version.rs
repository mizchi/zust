// `char::UNICODE_VERSION`: rustc's std's Unicode version, a `(u8, u8, u8)`, through either path (unicode-segmentation
// compares its tables' version with it)
const TABLES: (u8, u8, u8) = (17, 0, 0);
fn main() {
    println!("{:?}", char::UNICODE_VERSION);
    let v: (u8, u8, u8) = core::char::UNICODE_VERSION;
    println!("{} {} {}", v.0, v.1, v.2);
    println!("{}", TABLES == char::UNICODE_VERSION);
    let (major, _, _) = char::UNICODE_VERSION;
    println!("{}", major >= 15);
}
