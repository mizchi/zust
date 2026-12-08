fn first_invalid(base: u32, input: &str) -> Option<usize> {
    let is_valid = match base {
        2 => |b| matches!(b, b'0' | b'1' | b'_'),
        8 => |b| matches!(b, b'0'..=b'7' | b'_'),
        _ => |b| matches!(b, b'0'..=b'9' | b'_'),
    };
    input.bytes().position(|b| !is_valid(b))
}

fn main() {
    println!("{:?} {:?} {:?}", first_invalid(2, "10_01"), first_invalid(8, "078"), first_invalid(10, "19a"));
}
