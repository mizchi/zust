// A match in a static's const block takes its type from the arms when its let has none: `match 1u8 { 0 => 1u8, _ => !0 >> 4 }` is a u8 (15) (#682's review)
// With no typed arm, a let takes the type of a later assignment: `let x = match .. { 0 => 1, _ => (!0 >> 4) & 255 }; t[3] = x;` is a u8 (15), in a `while` body too
static T: [u8; 6] = const {
    let mut t = [0u8; 6];
    let x = match 1u8 { 0 => 1u8, _ => !0 >> 4 };
    t[0] = x;
    let y = match 5u8 { 0..=3 => 1u8, 4 | 5 => 2, _ => 3 };
    t[1] = y;
    let z: u8 = match 9u8 { 0 => 7, _ => 9 };
    t[2] = z;
    let w = match 1u8 { 0 => 1, _ => (!0 >> 4) & 255 };
    t[3] = w;
    let v = !0 >> 3;
    let mut i = 0;
    while i < 1 {
        t[4] = v;
        i += 1;
    }
    let u = !0 >> 6;
    t[5] |= u;
    t
};
fn main() { println!("{:?}", T); }
