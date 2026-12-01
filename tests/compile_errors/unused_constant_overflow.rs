macro_rules! unused { () => { const BAD: u8 = 1/0; }; }
const BAD: u8 = 255 + 1;
fn main() {}
