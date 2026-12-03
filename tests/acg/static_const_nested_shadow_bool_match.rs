// In a static's block: a nested block's `let` named as the tail array is another local (an i32 here), and a
// `match` with bool arms gives a bool
static T: [u8; 1] = {
    let mut t = [0u8; 1];
    let mut out = 0u8;
    if true {
        let t = (!0 >> 4) & 255;
        out = t as u8;
    }
    t[0] = out;
    t
};
static B: [u8; 2] = {
    let mut t = [0u8; 2];
    let b = match 0u8 { 0 => true, _ => false };
    if !b { t[0] = 1; }
    if b { t[1] = 2; }
    t
};
fn main() { println!("{:?} {:?}", T, B); }
