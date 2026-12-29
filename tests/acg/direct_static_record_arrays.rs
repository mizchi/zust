struct Data {
    values: [u8; 8],
}
const fn make(n: i32) -> u8 {
    (n * 2 + 3) as u8
}
static BYTES: Data = {
    let mut values = [0u8; 8];
    let mut i = 0;
    while i < values.len() {
        let mut n = i as i32;
        if i == 0 {
            n += 1;
        }
        values[i] = make(n);
        i += 1;
    }
    Data { values }
};
fn main() {
    println!(
        "{} {} {}",
        BYTES.values[0], BYTES.values[2], BYTES.values[7]
    );
}
