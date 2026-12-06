struct Pair {
    high: u64,
    low: u64,
}

const fn pair(value: u64) -> Pair {
    let mut pair = if value >= 2 {
        Pair { high: value, low: value << 3 }
    } else {
        Pair { high: value + 1, low: (value + 1) << 4 }
    };
    pair.low -= value & 1;
    pair
}

struct Table {
    values: [u64; 8],
}

impl Table {
    const fn new() -> Self {
        let mut values = [0; 8];
        let mut i = 0;
        while i < 4 {
            let entry = pair(i as u64);
            values[i * 2] = entry.high;
            values[i * 2 + 1] = entry.low;
            i += 1;
        }
        Table { values }
    }
}

static TABLE: Table = Table::new();
static DIRECT: Pair = pair(3);
static PROJECTED: u64 = pair(2).low;

fn main() {
    println!("{:?}", TABLE.values);
    println!("{} {} {}", DIRECT.high, DIRECT.low, PROJECTED);
}
