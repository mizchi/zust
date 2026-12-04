#[inline(never)]
fn cast() -> &'static u64 { &(7u32 as u64) }

#[inline(never)]
fn tuple() -> &'static (u8, u64) { &(1, 2 + 3) }

#[inline(never)]
fn array() -> &'static [u32; 2] { &[1 + 1, 4 * 2] }

#[inline(never)]
fn from_byte() -> &'static u8 { &(b'a' + 1) }

#[inline(never)]
fn not() -> &'static bool { &!true }

#[inline(never)]
fn limit() -> &'static u32 { &u32::MAX }

#[inline(never)]
fn nested() -> &'static (u32, &'static [u8]) { &(u32::MAX - 1, b"ab") }

#[inline(never)]
fn widths() -> &'static (u8, u16, u64, i8, u32) {
    &(!0u8 >> 4u32, 0x1234u16 ^ 0xff, -1i8 as u64, -128i8 >> 7u32, u16::BITS)
}

#[inline(never)]
fn clobber(seed: u64) -> u64 {
    let a = [seed; 32];
    a.iter().fold(seed, |s, x| s.wrapping_add(*x ^ s.rotate_left(3)))
}

fn main() {
    let c = cast();
    let t = tuple();
    let a = array();
    let b = from_byte();
    let n = not();
    let l = limit();
    let p = nested();
    let w = widths();
    let c2 = clobber(0x1111_1111_1111_1111);
    assert!(c2 != 0);
    assert_eq!(*c, 7);
    assert_eq!(*t, (1, 5));
    assert_eq!(*a, [2, 8]);
    assert_eq!(*b, 98);
    assert!(!*n);
    assert_eq!(*l, 4294967295);
    assert_eq!(p.0, 4294967294);
    assert_eq!(p.1, b"ab");
    assert_eq!(*w, (15, 0x12cb, u64::MAX, -1, 16));
}
