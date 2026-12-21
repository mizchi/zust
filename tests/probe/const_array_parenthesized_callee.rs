const fn next(x: u8) -> u8 {
    x + 1
}
macro_rules! invoke {
    ($c:expr, $a:expr) => {
        ($c)($a)
    };
}
const fn table() -> [u8; 4] {
    let mut t = [0u8; 4];
    let mut i = 0;
    while i < 4 {
        let v = invoke!(next, i as u8);
        t[i] = v;
        i += 1;
    }
    t
}
static T: [u8; 4] = table();
fn main() {
    println!("{:?}", T);
}
