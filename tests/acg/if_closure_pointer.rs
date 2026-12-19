fn select(first: bool) -> u8 {
    let function = if first { |value: u8| value } else { |value: u8| value + 1 };
    function(1)
}

fn main() {
    println!("{}", select(true));
    println!("{}", select(false));
}
