fn formatted_width(year: i16, digits: u8) -> usize {
    let sign_width = if year < 0 { 1 } else { 0 };
    let year_width = digits.clamp(4, 6);
    let width = sign_width + year_width + 6;
    width as usize
}

fn main() {
    assert_eq!(formatted_width(-3, 2), 11);
    assert_eq!(formatted_width(3, 7), 12);
}
