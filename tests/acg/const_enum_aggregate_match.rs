#[derive(Debug)]
struct Lang([u8; 3]);

const fn parse_code(first: u8) -> Result<Lang, ()> {
    if first == b'!' {
        Err(())
    } else {
        Ok(Lang([first, b'n', b'd']))
    }
}

static GOOD: Lang = const {
    use crate::Lang;
    match parse_code(b'u') {
        Ok(value) => value,
        Err(()) => Lang([b'e', b'r', b'r']),
    }
};

static BAD: Lang = const {
    match parse_code(b'!') {
        Ok(value) => value,
        Err(()) => Lang([b'e', b'r', b'r']),
    }
};

fn main() {
    println!("{:?} {:?}", GOOD.0, BAD.0);
}
