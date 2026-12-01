// The array a static's block gives, written with no element type (`[0; 2]`), has the static's: `!t[0] >> 4` is a u8's
static T: [u8; 2] = {
    let mut t = [0; 2];
    t[0] = (!t[0] >> 4) as u8;
    let mut i = 1;
    while i < 2 {
        t[i] = !t[i - 1];
        i += 1;
    }
    t
};
fn main() {
    println!("{:?}", T);
}
