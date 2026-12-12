struct Late([u8; width(Wide::DEFAULT)]);

struct Byte {
    x: u8,
}

impl Byte {
    const MAX: Self = Self { x: !0 };
}

struct Check([u8; ((Byte::MAX.x as usize) == 255) as usize]);

struct Wide {
    x: usize,
}

impl Wide {
    const DEFAULT: Self = Self { x: 3 };
}

const fn width(wide: Wide) -> usize {
    wide.x
}

fn main() {
    println!("{} {}", std::mem::size_of::<Check>(), std::mem::size_of::<Late>());
}
