#[derive(Clone, Copy)]
struct Pair { high: u8, low: u16 }
struct NonCopy { value: u32 }

const FLAGS: [u8; 2] = [!0 >> 4, 9];
const PAIRS: [Pair; 2] = [Pair { high: 5, low: 200 }, Pair { high: 7, low: 300 }];
const NON_COPY: [NonCopy; 1] = [NonCopy { value: 19 }];

static DIRECT: u64 = unsafe { *FLAGS.as_ptr() as u64 };
static FIELD: u16 = unsafe { (*PAIRS.as_ptr().add(1)).low };
static PAIR: Pair = unsafe { *PAIRS.as_ptr().add(1) };
static NON_COPY_FIELD: u32 = unsafe { (*NON_COPY.as_ptr()).value };

const fn read(index: usize) -> u16 {
    const COUNT: usize = PAIRS.len();
    let pair = unsafe { *PAIRS.as_ptr().add(index % COUNT) };
    pair.low + pair.high as u16
}

static COMPUTED: u16 = read(1);

fn main() {
    assert_eq!(NON_COPY_FIELD, 19);
    println!("{} {} {} {} {}", DIRECT, FIELD, PAIR.high, PAIR.low, COMPUTED);
}
