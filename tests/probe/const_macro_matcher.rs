macro_rules! value {
    (const $number:expr) => { $number };
}
macro_rules! dispatch {
    (tag $value:expr) => { $value };
    (tag $($tokens:tt)+) => { value!($($tokens)+) };
}

fn main() {
    assert_eq!(dispatch!(tag const 5), 5);
    assert_eq!(dispatch!(tag 7 + 1), 8);
}
