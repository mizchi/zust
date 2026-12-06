struct Raw([u8; 3]);

impl Raw {
    const fn little(c: u32) -> Self {
        let [b0, b1, b2, _] = c.to_le_bytes();
        Self([b0, b1, b2])
    }

    const fn big(c: i32) -> Self {
        let [high, _, _, low] = c.to_be_bytes();
        let [first, middle, last] = [high, 31, low];
        Self([first, middle, last])
    }
}

static LITTLE: Raw = Raw::little(0x00_21_20_1f);
static BIG: Raw = Raw::big(-2);

fn main() {
    println!("{:?} {:?}", LITTLE.0, BIG.0);
}
