const fn field_width(input: &str) -> usize {
    let mut raw = 0;
    let mut index = 0;
    while index < input.len() {
        if input.as_bytes()[index] == b'#' {
            raw += 1;
        }
        index += 1;
    }
    input.len() - 2 * raw
}

const fn count_even(end: u8) -> u8 {
    let mut index = 0u8;
    let mut count = 0u8;
    while index < end {
        let increment = index & 1;
        if increment == 0 {
            count += 1;
        } else {
            let count = 31u8;
            let _unused = count;
        }
        index += 1;
    }
    count
}

static FIELD: [u8; field_width("prefix.r#type")] = [31; field_width("prefix.r#type")];
const EMPTY: usize = field_width("");
const COUNT: u8 = count_even(5);

fn main() {
    println!("{} {} {} {}", FIELD.len(), FIELD[0], EMPTY, COUNT);
}
