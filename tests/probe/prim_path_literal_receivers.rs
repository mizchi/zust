// A path call of a primitive's method, `u16::to_le_bytes(a)`, whose argument is an integer literal's value: the
// literal has the primitive's type (fax's tiff.rs builds its entries' bytes this way).
#[derive(Clone, Copy)]
enum V {
    Short(u16),
    Long(u32),
    Rational(u32, u32),
    DataOffset,
}
use V::*;

fn entries() -> Vec<u8> {
    let header_data = [(256u16, Short(5)), (257, Long(7)), (258, Rational(1, 2)), (259, DataOffset)];
    let mut out: Vec<u8> = Vec::new();
    let ifd_end = 10usize;
    let header_size = 8usize;
    let mut num_rat = 0;
    for &(tag, val) in header_data.iter() {
        let (typ_num, val) = match val {
            Short(n) => (3, n as u32),
            Long(n) => (4, n),
            Rational(_, _) => {
                let o = ifd_end + 8 * num_rat;
                num_rat += 1;
                (5, o as u32)
            }
            DataOffset => (4, header_size as u32),
        };
        let count = 1;
        out.extend_from_slice(&u16::to_le_bytes(tag));
        out.extend_from_slice(&u16::to_le_bytes(typ_num));
        out.extend_from_slice(&u32::to_le_bytes(count));
        out.extend_from_slice(&u32::to_le_bytes(val));
    }
    out
}

fn bytes() -> String {
    let k = 2u8;
    let a = 3;
    let b = match k {
        0 => 3,
        _ => 4,
    };
    let (c, d) = (5, 1u32);
    let t = (7, 8);
    let e: [u8; 2] = u16::to_le_bytes(t.0);
    format!(
        "{:?} {:?} {:?} {:?} {} {} {} {}",
        u16::to_le_bytes(a),
        u16::to_be_bytes(b),
        u16::to_le_bytes(c),
        e,
        d,
        t.1,
        size_of_val(&a),
        size_of_val(&t.0)
    )
}

fn values() -> String {
    let a = 1;
    let b = 200;
    let c = 3;
    let x = 2.25;
    format!(
        "{} {} {:?} {} {} {} {} {}",
        u8::leading_zeros(a),
        u8::wrapping_add(b, 100),
        u8::checked_mul(c, 100),
        f32::sqrt(x),
        u8::is_ascii_digit(&48),
        size_of_val(&a),
        size_of_val(&b),
        size_of_val(&x)
    )
}

// (and a value whose type nothing gave before the path: a closure's parameter, a parse's or a default's)
fn untyped() -> String {
    let f = |x| u8::count_ones(x);
    let a = Default::default();
    let b = "300".parse().unwrap();
    let c = u16::swap_bytes(b);
    format!("{} {} {} {} {}", f(255), u8::count_ones(a), c, size_of_val(&a), size_of_val(&b))
}

fn main() {
    println!("{:?}", entries());
    println!("{}", bytes());
    println!("{}", values());
    println!("{}", untyped());
}
