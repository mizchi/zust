// An array literal's `.len()` as an array length: a macro's count of its repetitions (bindgen's
// `[(Self, u64); [$($minor,)*].len()]`), in a const's type, a fn's result, a let's annotation and a repeat.
#[derive(Debug, Copy, Clone, PartialEq)]
struct Target(u64);

macro_rules! targets {
    ($($variant:ident => $minor:literal),* $(,)?) => {
        impl Target {
            $(const $variant: Self = Self($minor);)*
            const ALL: [u64; [$($minor,)*].len()] = [$($minor,)*];
            const fn stable_releases() -> [(Self, u64); [$($minor,)*].len()] {
                [$((Self::$variant, $minor),)*]
            }
        }
    };
}

targets! { R70 => 70, R77 => 77, R73 => 73 }

const LATEST: Target = {
    let targets = Target::stable_releases();
    let mut i = 0;
    let mut latest = None;
    let mut latest_minor = 0;
    while i < targets.len() {
        let (t, m) = targets[i];
        if latest_minor < m {
            latest_minor = m;
            latest = Some(t);
        }
        i += 1;
    }
    match latest {
        Some(t) => t,
        None => unreachable!(),
    }
};

fn main() {
    println!("{:?} {:?}", LATEST, Target::ALL);
    let n: [u8; [(); 4].len()] = [7; 4];
    println!("{:?}", n);
    let k = [0u16; [1, 2].len() * 3];
    println!("{}", k.len());
}
