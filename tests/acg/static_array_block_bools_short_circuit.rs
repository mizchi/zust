static S: [u8; 2] = {
    let mut t = [0u8; 2];
    let mut i = 0;
    while i < 2 && t[i] == 0 {
        t[i] = 1;
        i += 1;
    }
    t
};
static B: [u8; 3] = {
    let b = true;
    let c: bool = false;
    let mut d = 1 < 2 || c;
    let mut t = [0u8; 3];
    t[0] = (!b) as u8;
    t[1] = (!c) as u8 + 1;
    d = !d;
    t[2] = d as u8;
    t
};
static U: [u16; 1] = {
    let aux: [u8; 1] = [0; 1];
    let mut t = [0u16; 1];
    t[0] = (!aux[0] >> 4) as u16;
    t
};
#[allow(dead_code)]
enum A { X = B2::X as isize }
#[allow(dead_code)]
struct Wrapper<T>(A, T);
enum B2 { X = 7 }
fn main() {
    let w = Wrapper(A::X, 1u8);
    println!("{:?} {:?} {:?} {} {}", S, B, U, w.0 as isize, w.1 + B2::X as u8);
}
