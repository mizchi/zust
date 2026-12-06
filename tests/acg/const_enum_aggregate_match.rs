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

struct Value(u16);

enum Payload {
    Byte(u8),
    Unit(()),
}

const SOURCE: Payload = Payload::Byte(!0);

const fn wrapped_unit(unit: ()) -> Payload {
    Payload::Unit(unit)
}

static WIDE: Value = match SOURCE {
    Payload::Byte(value) if value == u8::MAX => Value(value as u16),
    Payload::Byte(_) | Payload::Unit(()) => Value(0),
};

static UNIT: Value = match wrapped_unit(()) {
    Payload::Byte(_) => Value(0),
    Payload::Unit(()) => Value(41),
};

const fn optional() -> Option<u8> {
    Some(7)
}

const fn array() -> [u8; 1] {
    let value = [if true {
        match optional() {
            Some(value) => value,
            None => 0,
        }
    } else {
        0
    }];
    value
}

static ARRAY: [u8; 1] = array();

fn main() {
    println!("{:?} {:?}", GOOD.0, BAD.0);
    println!("{} {} {}", WIDE.0, UNIT.0, ARRAY[0]);
}
