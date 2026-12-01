static T: [u16; 3] = {
    let x = 0u8;
    let n: u8 = 0;
    let mut t = [0u16; 3];
    t[0] = (!x >> 4) as u16;
    t[1] = (!n) as u16;
    let mut i = 0;
    while i < 1 { t[2] = (i as u16).reverse_bits() | 1; i += 1; }
    t
};
static M: [i128; 2] = {
    let mut t = [i128::MIN; 2];
    t[0] = t[0];
    t[1] = t[1] + 1;
    t
};
static B: [u8; 2] = {
    let mut aux = [250u8; 2];
    aux[0] = aux[0] + 5;
    let mut t = [0u8; 2];
    t[0] = aux[0];
    t[1] = aux[1].wrapping_add(10);
    t
};
const R: u8 = 1u8.rotate_left(256 / 128);
const S: u16 = 0x8001u16.rotate_right(300 / 100);
const Q: u8 = 1u8.rotate_left(200 + 100);
fn main() {
    println!("{:?} {:?} {:?} {} {} {}", T, M, B, R, S, Q);
}
