// An untyped `let` whose later assignment goes to a local declared after it: the type is that local's own, read from
// its `let` (a written type or a literal's suffix), not an earlier local's of the same name (#682's review)
static T: [u8; 1] = {
    let mut t = [0u8; 1];
    let dst = 0u16;
    let x = (!0 >> 4) & 255;
    let mut dst = 0u8;
    dst = x;
    t[0] = dst;
    t
};
static U: [u8; 2] = {
    let mut t = [0u8; 2];
    let x = 5u8;
    let mut d = 0u8;
    d = x;
    t[0] = d;
    let y = 7;
    let mut e = 0u8;
    e = y;
    t[1] = e;
    t
};
fn main() { println!("{:?} {:?}", T, U); }
