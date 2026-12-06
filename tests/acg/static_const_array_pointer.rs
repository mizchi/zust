#[derive(Clone, Copy)]
struct Pair { high: u8, low: u16 }

const FLAGS: [u8; 2] = [!0 >> 4, 9];
const PAIRS: [Pair; 2] = [Pair { high: 5, low: 200 }, Pair { high: 7, low: 300 }];

static DIRECT: u64 = unsafe { *FLAGS.as_ptr() as u64 };
static FIELD: u16 = unsafe { (*PAIRS.as_ptr().add(1)).low };
static PAIR: Pair = unsafe { *PAIRS.as_ptr().add(1) };

const fn read(index: usize) -> u16 {
    const COUNT: usize = PAIRS.len();
    let pair = unsafe { *PAIRS.as_ptr().add(index % COUNT) };
    pair.low + pair.high as u16
}

static COMPUTED: u16 = read(1);

fn main() {
    println!("{} {} {} {} {}", DIRECT, FIELD, PAIR.high, PAIR.low, COMPUTED);
}
