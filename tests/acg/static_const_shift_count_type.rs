static T: [u8; 3] = {
    let mut t = [0u8; 3];
    let s = 3;
    let mut x = 1;
    x <<= s;
    t[0] = x;
    let y = 200 + 100;
    let mut u = 0u16;
    let t2 = 0;
    u = y;
    t[1] = (u & 255) as u8;
    let z = !0;
    t[2] = z;
    t
};
fn main() { println!("{:?}", T); }
