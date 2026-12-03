// A match in a static's const block takes its type from the arms when its let has none: `match 1u8 { 0 => 1u8, _ => !0 >> 4 }` is a u8 (15) (#682's review)
static T: [u8; 3] = const {
    let mut t = [0u8; 3];
    let x = match 1u8 { 0 => 1u8, _ => !0 >> 4 };
    t[0] = x;
    let y = match 5u8 { 0..=3 => 1u8, 4 | 5 => 2, _ => 3 };
    t[1] = y;
    let z: u8 = match 9u8 { 0 => 7, _ => 9 };
    t[2] = z;
    t
};
fn main() { println!("{:?}", T); }
