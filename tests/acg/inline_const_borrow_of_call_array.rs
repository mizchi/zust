struct Raw([u8; 3]);

impl Raw {
    const fn make(x: u8) -> Self {
        Self([x, 0, 1])
    }
}

fn words(value: u8) -> &'static [Raw] {
    match value {
        0 => const { &[Raw::make(31), Raw::make(33)] },
        _ => const { &[Raw::make(37), Raw::make(39)] },
    }
}

fn main() {
    let first = words(0);
    let second = words(1);
    println!("{} {} {} {}", first[0].0[0], first[1].0[0], second[0].0[0], second[1].0[0]);
}
