struct Feature(usize);
enum Arch {
    First,
    Second,
}
struct Flags {
    mask: [bool; FEATURES.len()],
}
const FEATURES: &[(Arch, &str, &str, &[Feature])] = &[
    (Arch::First, "a", "first", &[]),
    (Arch::Second, "b", "second", &[Feature(0)]),
];
const EMPTY: &[Feature] = &[];
fn main() {
    let flags = Flags {
        mask: [false; FEATURES.len()],
    };
    let empty = [true; EMPTY.len()];
    println!("{} {}", flags.mask.len(), empty.len());
}
