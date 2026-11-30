// `char::UNICODE_VERSION`: the std's Unicode version, a `(u8, u8, u8)`, through either path (unicode-segmentation
// compares its tables' version with it). The version itself moves with rustc's, so only its shape is printed
const TABLES: (u8, u8, u8) = (15, 1, 0);
fn main() {
    let v: (u8, u8, u8) = core::char::UNICODE_VERSION;
    println!("{}", v == char::UNICODE_VERSION);
    println!("{}", TABLES == char::UNICODE_VERSION);
    let (major, minor, _) = char::UNICODE_VERSION;
    println!("{} {}", major >= 15, minor < 10);
}
