fn fields() -> Result<(u8, u8), ()> {
    Ok((4, 6))
}

fn parse(input: Option<&str>, separate: bool) -> Result<u8, ()> {
    if let Some(text) = input && !text.is_empty() {
        let (head, tail, extra, last);
        if separate {
            (head, tail) = fields()?;
        } else if let Ok(value) = text.parse() {
            (head, tail) = (1u8, value);
        } else {
            return Err(());
        }
        (extra, last) = fields()?;
        Ok(head + tail + extra + last)
    } else {
        let (head, tail);
        (head, tail) = fields()?;
        Ok(head + tail)
    }
}

fn main() {
    assert_eq!(parse(Some("5"), false), Ok(16));
    assert_eq!(parse(Some("x"), true), Ok(20));
    assert_eq!(parse(Some("x"), false), Err(()));
    assert_eq!(parse(None, false), Ok(10));
}
