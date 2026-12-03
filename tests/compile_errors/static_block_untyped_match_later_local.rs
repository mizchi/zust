// A static's block whose untyped `let` is a `match`, assigned to a local declared after it that has no type of its
// own: the value is not kept with a guessed type (rustc infers u8 through the later local and stores 15; a guessed
// type would store 255), so the block is reported as unsupported
static T: [u8; 1] = {
    let mut t = [0u8; 1];
    let dst = 0u16;
    let x = match 1u8 { 0 => 1, _ => (!0 >> 4) & 255 };
    let mut dst = 0;
    dst = x;
    t[0] = dst;
    t
};
fn main() {
    println!("{:?}", T);
}
