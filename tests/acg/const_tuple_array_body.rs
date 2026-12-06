struct Text<const WIDTH: usize>([u8; WIDTH]);

impl<const N: usize> Text<N> {
    const fn new(input: &str) -> Self {
        let input = input.as_bytes();
        let mut output = [0u8; N];
        let mut read = 0;
        let mut written = 0;
        while read < input.len() {
            if input[read] == b'r' && read + 1 < input.len() && input[read + 1] == b'#' {
                read += 2;
            }
            output[written] = input[read];
            written += 1;
            read += 1;
        }
        assert!(written == N);
        Self(output)
    }
}

static SHORT: Text<3> = Text::new("r#abc");
static LONG: Text<5> = Text::new(::core::stringify!(a.r#bcd));

fn main() {
    println!("{:?} {:?}", SHORT.0, LONG.0);
}
