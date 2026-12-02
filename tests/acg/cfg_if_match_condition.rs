// A `#[cfg(..)]` that is false on an `if` whose condition holds blocks, `if match a { .. } && match b { .. } { .. }`
// (syn's fixup.rs): the whole statement goes, not the part up to the first block
fn f(a: u8, b: u8) -> u8 {
    #[cfg(feature = "nope")]
    if match a {
        0 => false,
        _ => true,
    } && match b {
        1 => true,
        _ => false,
    } && (a < 5)
        && b > 0
    {
        return 1;
    }
    #[cfg(not(feature = "nope"))]
    if match a {
        0 => false,
        _ => true,
    } && match b {
        1 => true,
        _ => false,
    } {
        return 2;
    }
    0
}

fn main() {
    println!("{} {} {}", f(1, 1), f(0, 1), f(2, 2));
    #[cfg(any())]
    if true { let _: [u8; 0] = [#[cfg(any())] 1]; }
    &&side_effect();
}

fn side_effect() -> bool {
    println!("keep");
    true
}
