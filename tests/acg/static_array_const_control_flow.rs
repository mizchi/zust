// Static integer arrays evaluated with loop control and with an inline const in a struct field (#664).
static REVERSE: [u8; 256] = {
    let mut table = [0; 256];
    let mut i = 0u8;
    loop {
        table[i as usize] = i.reverse_bits();
        if i == u8::MAX {
            break;
        }
        i += 1;
    }
    table
};

struct Table {
    bytes: [u8; 6],
}

static LOOKUP: Table = Table {
    bytes: const {
        let mut table = [0; 6];
        let mut i = 0;
        while i < 6 {
            let slot = i;
            i += 1;
            if slot == 4 {
                continue;
            }
            let mut value = match slot as u8 {
                0..=1 | 3 => { 10 }
                2 => 20,
                _ => 30,
            };
            if slot < 2 {
                let slot = 4;
                value += slot;
            } else if slot == 3 {
                value += 2;
            } else {
                value += 1;
            }
            table[slot] = value;
        }
        if table[0] != 14 {
            panic!();
        }
        table
    },
};

static TYPED_MATCH: [u16; 4] = {
    let mut table = [0; 4];
    table[0] = (match 0 { 0 => !0 >> 4, _ => 0u8 }) as u16;
    table[1] = match !0 >> 4 { 15u8 => 1, _ => 2 };
    table[2] = match !0 >> 4 { 1 | 14..=15u8 => 3, _ => 4 };
    let signed = match !0 >> 4 { -1i8 => 5, _ => 6 };
    table[3] = signed;
    table
};

fn main() {
    println!("{} {} {} {:?}", REVERSE[1], REVERSE[129], REVERSE[255], LOOKUP.bytes);
    println!("{:?}", TYPED_MATCH);
}
