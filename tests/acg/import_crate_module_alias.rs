mod fallback {
    pub(crate) type Cursor = u32;
}

mod iter {
    use crate::{implementation as imp};

    pub struct Tokens {
        pub cursor: imp::Cursor,
    }
}

use crate::fallback as implementation;

fn main() {
    println!("{}", iter::Tokens { cursor: 31 }.cursor);
}
