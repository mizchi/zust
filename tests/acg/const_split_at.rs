// `split_at` of constant slices and strings in statics' initializers, whose value is data made at compile time
static ALL: &[&str] = &["rename", "skip", "serialize_with", "with"];
// (schemars_derive's)
static KNOWN: &[&str] = ALL.split_at(ALL.len() - 2).0;
static MIDDLE: &[&str] = ALL.split_at(3).0.split_at(1).1;
static HALVES: (&[&str], &[&str]) = ALL.split_at(3);
static NONE: &[&str] = ALL.split_at(4).1;
static FIRST_EMPTY: bool = ALL.split_at(0).0.is_empty();

static ARRAY: [(u32, &str); 3] = [(1, "x"), (2, "y"), (3, "z")];
static REST: &[(u32, &str)] = ARRAY.split_at(1).1;
const WORDS: [u64; 4] = [1, 2, 3, 4];
static LAST: &[u64] = WORDS.split_at(2).1;
const EMPTY: &[u32] = &[];
static STILL_EMPTY: &[u32] = EMPTY.split_at(0).0;

const TEXT: &str = "héllo";
static START: &str = TEXT.split_at(3).0;
static PARTS: (&str, &str) = TEXT.split_at(1);

const LEN: usize = WORDS.split_at(3).1.len() + ALL.split_at(1).1.len();

struct Table {
    names: &'static [&'static str],
    count: usize,
}
static TABLE: Table = Table { names: ALL.split_at(2).1, count: ALL.len() };

fn main() {
    println!("{KNOWN:?} {MIDDLE:?} {HALVES:?}");
    println!("{NONE:?} {} {FIRST_EMPTY}", NONE.iter().count());
    // (a part of a static's array is in it, not a copy)
    println!("{REST:?} {}", std::ptr::eq(&REST[0], &ARRAY[1]));
    println!("{LAST:?} {STILL_EMPTY:?}");
    println!("{START:?} {PARTS:?}");
    println!("{LEN} {:?}", [0u8; LEN]);
    println!("{:?} {}", TABLE.names, TABLE.count);
}
