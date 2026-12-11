static FORWARD: [u8; 4] = [2, 0, 3, 1];
static INVERSE: [u8; 4] = {
    let mut table = [0; 4];
    let mut i = 0;
    while i < 4 {
        table[FORWARD[i] as usize] = i as u8;
        i += 1;
    }
    table
};
fn main() {
    assert_eq!(INVERSE, [1, 3, 0, 2]);
}
