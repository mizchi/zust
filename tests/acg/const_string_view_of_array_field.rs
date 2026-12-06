struct Text<const N: usize>([u8; N]);

impl<const N: usize> Text<N> {
    const fn as_str(&self) -> &str {
        unsafe { core::str::from_utf8_unchecked(self.0.as_slice()) }
    }
}

const NAME: Text<5> = Text(*b"caf\xC3\xA9");
const EMPTY: Text<0> = Text([]);
static FIELDS: &[&str] = &["message", { NAME.as_str() }, EMPTY.as_str()];

fn main() {
    println!("{} {} {} {}", FIELDS[0], FIELDS[1], FIELDS[1].len(), FIELDS[2].len());
}
