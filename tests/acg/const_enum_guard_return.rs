struct Code(u8);

const fn code(bytes: &[u8]) -> Result<Code, u8> {
    if bytes.is_empty() {
        return Err(1);
    }
    if bytes.len() > 3 {
        return Err(2);
    }
    Ok(Code(12))
}

static LONG: Code = const {
    match code("long".as_bytes()) {
        Ok(value) => value,
        Err(error) => Code(error),
    }
};

static EMPTY: Code = const {
    match code("".as_bytes()) {
        Ok(value) => value,
        Err(error) => Code(error),
    }
};

static SHORT: Code = const {
    match code("ab".as_bytes()) {
        Ok(value) => value,
        Err(error) => Code(error),
    }
};

fn main() {
    println!("{} {} {}", LONG.0, EMPTY.0, SHORT.0);
}
