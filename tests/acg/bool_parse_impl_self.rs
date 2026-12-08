trait ParseValue: Sized {
    fn parse_value(input: &str) -> Result<Self, &'static str>;
}

impl ParseValue for bool {
    fn parse_value(input: &str) -> Result<Self, &'static str> {
        input.parse().map_err(|_| "invalid")
    }
}

fn main() {
    let valid = <bool as ParseValue>::parse_value("true");
    let invalid = <bool as ParseValue>::parse_value("1");
    println!("{:?} {:?}", valid, invalid);
}
