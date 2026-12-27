use std::{cell::LazyCell, sync::LazyLock};

static BYTES: LazyLock<Vec<u8>> = LazyLock::new(|| {
    if let Some(value) = option_env!("ZUSTC_TEST_OPTIONAL_BYTES_74") {
        value.as_bytes().to_vec()
    } else {
        vec![3, 7, 11]
    }
});
fn bytes() -> &'static [u8] {
    &BYTES
}

fn main() {
    let data = bytes();
    assert_eq!(
        data,
        option_env!("ZUSTC_TEST_OPTIONAL_BYTES_74").map_or(&[3, 7, 11][..], |s| s.as_bytes())
    );
    let word: LazyCell<String> = LazyCell::new(|| String::from("ready"));
    let as_str: &str = &word;
    println!("{}", as_str);
    let mut numbers: LazyLock<Vec<u8>> = LazyLock::new(|| vec![2, 3]);
    let slice: &mut [u8] = &mut numbers;
    slice[1] = 17;
    println!("{}", numbers[1]);
}
