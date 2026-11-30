//! The checked forms answer None at a byte inside a char (and do not panic): `str::get` of every range of a string
//! with two- and three-byte chars, and `is_char_boundary`.
//@ pattern: char boundary
//@ expect: run
fn main() {
    let s = String::from("añb€");
    let n = s.len();
    for a in 0..=n {
        for b in a..=n {
            if let Some(t) = s.get(a..b) {
                print!("[{a},{b})={t} ");
            }
        }
    }
    println!();
    println!("{:?} {:?} {:?}", s.get(2..), s.get(..2), s.get(1..3));
    println!("{} {} {}", s.is_char_boundary(2), s.is_char_boundary(3), s.is_char_boundary(100));
}
