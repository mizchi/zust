// The `len()` of a slice constant written out, whatever its elements are (tuples of enum variants, strings and
// nested slices, string slices), sizes an array type and an array repeat.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Arch {
    Arm,
    X86,
}

#[derive(Clone, Copy, Debug)]
struct Feature(usize);

const FEATURES: &[(crate::Arch, &str, &str, &[Feature])] = &[
    (crate::Arch::Arm, "neon", "NEON", &[]),
    (crate::Arch::X86, "sse2", "SSE2", &[Feature(0)]),
    (Arch::X86, "avx", "AVX", &[Feature(1), Feature(0)]),
];

const NAMES: &[&str] = &["a", "b", "c", "d"];
const PAIRS: &[(u8, u8)] = &[(1, 2), (3, 4)];

#[derive(Clone, Copy)]
struct Target {
    arch: Arch,
    features: [bool; FEATURES.len()],
    names: [u8; NAMES.len()],
}

const fn find(arch: Arch, name: &str) -> Option<usize> {
    let mut i = 0;
    while i < FEATURES.len() {
        if FEATURES[i].0 as u8 == arch as u8 && FEATURES[i].1.len() == name.len() {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn main() {
    let mut t = Target { arch: Arch::X86, features: [false; FEATURES.len()], names: [0; NAMES.len()] };
    if let Some(i) = find(t.arch, "avx") {
        t.features[i] = true;
        for f in FEATURES[i].3 {
            t.features[f.0] = true;
        }
    }
    let pairs = [0u8; PAIRS.len()];
    t.names[NAMES.len() - 1] = PAIRS[1].1;
    println!("{:?} {:?} {} {:?}", t.features, t.names, pairs.len(), FEATURES[0].0);
}
