fn bits_to_ascii(mut bits: Vec<usize>) -> String {
    while bits.len() % 6 != 0 { bits.push(0); }
    let bit_strings = bits.iter().map(|bit| bit.to_string()).collect::<Vec<_>>();
    let bytes = bit_strings
        .chunks(6)
        .map(|chunk| chunk.join(""))
        .map(|bit_string| usize::from_str_radix(&bit_string, 2));
    bytes.map(|byte| char::from((63 + byte.unwrap()) as u8)).collect()
}

fn main() { println!("{}", bits_to_ascii(vec![1, 0, 1, 1, 0, 1, 1])); }
