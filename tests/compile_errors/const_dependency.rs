const SECOND: u8 = if false { FIRST } else { 1 / 0 };
const FIRST: u8 = 255 + 1;
const _: [u8; 1] = [1 / 0];

fn main() {
    let _ = SECOND;
}
