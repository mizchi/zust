// Panics std raises in its own source (rustc's location is there, in library/core): only their messages and exit codes
// are compared with rustc's (tests/panic_loc.rs, std_panic_messages_like_rustc). The case is the first argument.
use std::ops::Bound;

fn main() {
    let case: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(0);
    let x = [0u8; 8];
    let p = x.as_ptr();
    let mut s = String::from("h\u{e9}llo");
    match case {
        // (`align_offset` of an alignment that is no power of two: 3, then 0)
        0 => println!("{}", p.align_offset(3)),
        1 => println!("{}", p.align_offset(0)),
        // (`String::extend_from_within`'s range checks, std's slice::range: one past usize::MAX at either end, a start
        // after the end, an end past the length (checked first, and reported as written), an excluded start at the end,
        // a start inside a char; then Vec's, the same checks)
        2 => s.extend_from_within(..=usize::MAX),
        3 => s.extend_from_within((Bound::Excluded(usize::MAX), Bound::Unbounded)),
        4 => s.extend_from_within(3..2),
        5 => s.extend_from_within(2..9),
        6 => s.extend_from_within(2..3),
        7 => s.extend_from_within(..=9),
        8 => s.extend_from_within(9..8),
        9 => s.extend_from_within((Bound::Excluded(9), Bound::Unbounded)),
        10 => s.extend_from_within(4..=2),
        11 => s.extend_from_within((Bound::Excluded(3), Bound::Excluded(3))),
        12 => vec![1u8, 2, 3].extend_from_within(..=3),
        13 => vec![1u8, 2, 3].extend_from_within(2..1),
        // (`Vec::splice`'s)
        14 => drop(vec![1u8, 2, 3].splice(9.., [5])),
        15 => drop(vec![1u8, 2, 3].splice(2..1, [5])),
        16 => drop(vec![1u8, 2, 3].splice(..9, [5])),
        17 => drop(vec![1u8, 2, 3].splice(..=usize::MAX, [5])),
        _ => {
            s.extend_from_within(1..=2);
            s.extend_from_within(6..=5);
            let mut v = vec![1u8, 2, 3];
            v.extend_from_within(1..);
            println!("{} {} {:?}", p.align_offset(8) < 8, s, v);
        }
    }
}
