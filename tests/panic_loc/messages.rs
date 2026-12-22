// Panics std raises in its own source (rustc's location is there, in library/core): only their messages and exit codes
// are compared with rustc's (tests/panic_loc.rs, std_panic_messages_like_rustc). The case is the first argument.
fn main() {
    let case: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(0);
    let x = [0u8; 8];
    let p = x.as_ptr();
    let mut s = String::from("h\u{e9}llo");
    match case {
        // (`align_offset` of an alignment that is no power of two: 3, then 0)
        0 => println!("{}", p.align_offset(3)),
        1 => println!("{}", p.align_offset(0)),
        // (`String::extend_from_within`'s range checks: one past usize::MAX at either end, a start after the end, an
        // end past the length, a start inside a char)
        2 => s.extend_from_within(..=usize::MAX),
        3 => s.extend_from_within((std::ops::Bound::Excluded(usize::MAX), std::ops::Bound::Unbounded)),
        4 => s.extend_from_within(3..2),
        5 => s.extend_from_within(2..9),
        6 => s.extend_from_within(2..3),
        _ => {
            s.extend_from_within(1..=2);
            println!("{} {}", p.align_offset(8) < 8, s);
        }
    }
}
