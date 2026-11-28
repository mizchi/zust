// Panics std raises in its own source (rustc's location is there, in library/core): only their messages and exit codes
// are compared with rustc's (tests/panic_loc.rs, std_panic_messages_like_rustc). The case is the first argument.
fn main() {
    let case: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(0);
    let x = [0u8; 8];
    let p = x.as_ptr();
    match case {
        // (`align_offset` of an alignment that is no power of two: 3, then 0)
        0 => println!("{}", p.align_offset(3)),
        1 => println!("{}", p.align_offset(0)),
        _ => println!("{}", p.align_offset(8) < 8),
    }
}
