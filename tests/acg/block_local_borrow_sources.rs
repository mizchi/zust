fn trim_buffer(buffer: &mut [u8; 2]) -> &[u8] { &buffer[..1] }

fn inspect<'a>(source: &'a str, verify: bool) -> &'a str {
    let result = if verify {
        let expected = b'#';
        let verify_first = || source.as_bytes()[0] == expected;
        debug_assert!(verify_first());
        let mut buffer = [b'h', b'i'];
        let text = trim_buffer(&mut buffer);
        assert_eq!(text, b"h");
        &source[1..]
    } else {
        source
    };
    result
}
fn main() {
    println!("{} {}", inspect("#port", true), inspect("host", false));
}
