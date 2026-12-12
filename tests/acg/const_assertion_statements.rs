const fn twice(n: i32) -> i32 {
    let mut result = n * 2;
    if n == 0 {
        debug_assert!(n >= 0);
    } else if n == 1 {
        result += 1;
    } else if n == 2 {
        result += 2;
    } else {
        assert!(n == 3);
        result += 3;
    }
    if n < 0 {
        panic!("negative input");
    } else if n > 3 {
        panic!("input is too large");
    }
    result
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
