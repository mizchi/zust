#[repr(C)]
struct Tables {
    tag: u64,
    arrays: Arrays,
}

#[repr(C)]
struct Arrays {
    first: [u16; 3],
    second: [u16; 3],
}

static TABLES: Tables = Tables {
    tag: 1,
    arrays: Arrays {
        first: [3, 5, 8],
        second: [13, 21, 34],
    },
};
static FIRST: &[u16; 3] = &TABLES.arrays.first;
static SECOND: &[u16] = &TABLES.arrays.second;
const FIRST_TABLE: [&[u16; 3]; 1] = [&TABLES.arrays.first];
const SECOND_TABLE: [&[u16; 3]; 1] = [&TABLES.arrays.second];

#[inline(never)]
fn last(table: &[&[u16; 3]; 1]) -> u16 {
    table[0][2]
}

fn main() {
    println!("{}", std::ptr::eq(FIRST, &TABLES.arrays.first));
    println!("{} {}", SECOND.len(), SECOND[1]);
    println!("{} {}", last(&FIRST_TABLE), last(&SECOND_TABLE));
}
