macro_rules! generate {
    () => {
        fn text() -> &'static ::core::primitive::str {
            'done: loop {
                break 'done "ok";
            }
        }
    };
}

generate!();

fn main() {
    assert_eq!(text(), "ok");
}
