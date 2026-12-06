const fn twice(n: i32) -> i32 {
    debug_assert!(n >= 0);
    assert!(n <= 3);
    n * 2
}
static TABLE: [i32; 4] = {
    let mut values = [0; 4];
    let mut i = 0;
    while i < values.len() {
        assert!(i < 4);
        values[i] = twice(i as i32);
        i += 1;
    }
    values
};
fn main() {
    println!("{TABLE:?}");
}
