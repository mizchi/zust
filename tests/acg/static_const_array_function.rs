const fn build_table(shift: u32) -> [i16; 4] {
    let mut table = [0; 4];
    let mut i = 0;
    while i < table.len() {
        table[i] = (i as i16 - 2) << shift;
        i += 1;
    }
    table
}

static TABLE: [i16; 4] = build_table(3);

const fn replace<T: Copy, const N: usize>(mut dst: [T; N], src: &[T], start: usize) -> [T; N] {
    let mut i = 0;
    while i < src.len() {
        dst[start + i] = src[i];
        i += 1;
    }
    dst
}

struct Record {
    bytes: [i8; 6],
}

const fn signed_bytes(bytes: &[u8]) -> &[i8] {
    assert!(core::mem::size_of::<u8>() == core::mem::size_of::<i8>());
    let len = bytes.len();
    let ptr = bytes.as_ptr();
    unsafe { core::slice::from_raw_parts(ptr.cast::<i8>(), len) }
}

const fn make_record() -> Record {
    let bytes = 0x0403_fe01i32.to_le_bytes();
    let result = replace([0; 6], signed_bytes(&bytes), 1);
    Record { bytes: result }
}

static RECORD: Record = make_record();
static FLAGS: [bool; 4] = replace::<bool, 4>([false; 4], &[true, false, true], 1);

fn main() {
    assert_eq!(RECORD.bytes, [0, 1, -2, 3, 4, 0]);
    assert_eq!(FLAGS, [false, true, false, true]);
    println!("{:?}", TABLE);
}
