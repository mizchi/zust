// A static's array built by an inline `const { .. }` block with `while`, `if`, `|=`, a `match` on integer ranges and
// alternatives, and a `panic!` that is not reached (utf_types' UTF8_DATA, behind utf8_iter, #265)
struct Data {
    table: [u8; 16],
}
impl Data {
    const fn lookup(&self, first: u8, second: u8) -> u8 {
        self.table[second as usize] & self.table[first as usize + 8]
    }
}
static DATA: Data = Data {
    table: const {
        let mut table = [0u8; 16];
        let mut i = 0u16;
        while i < 8 {
            let second = i as u8;
            let mut combined = 1 << 2;
            if second < 2 || second > 5 {
                combined |= 1 << 3;
            }
            if second == 3 {
                combined |= 1 << 4;
            } else if second == 4 {
                combined |= 1 << 5;
            } else {
                combined |= 1;
            }
            table[second as usize] = combined;
            i += 1;
        }
        i = 0;
        while i < 8 {
            let first = i as u8;
            let lane = match first {
                0..=1 | 6 => 1 << 3,
                3 => {
                    1 << 4
                }
                4 => 1 << 5,
                _ => {
                    1 << 2
                }
            };
            table[8 + first as usize] = lane;
            i += 1;
        }
        i = 0;
        while i < 8 {
            if table[i as usize] & (1 << 2) == 0 {
                panic!();
            }
            i += 1;
        }
        table
    },
};
static PLAIN: [u8; 4] = const {
    let mut t = [1u8; 4];
    t[2] = 9;
    t
};
fn main() {
    println!("{:?}", DATA.table);
    println!("{} {} {} {:?}", DATA.lookup(0, 1), DATA.lookup(3, 3), DATA.lookup(5, 2), PLAIN);
}
