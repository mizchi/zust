struct Token<'a> {
    byte: &'a mut u8,
}

fn parse(input: &mut [u8]) -> usize {
    let mut cursor = 0;
    let mut cycles = 0;
    while cursor < input.len() {
        let mut iter = input[cursor..].iter_mut();
        let (token, used) = loop {
            let Some(first) = iter.next() else { return cycles };
            let first = Token { byte: first };
            if *first.byte != 2 {
                break (first, 1);
            }
            let Some(second) = iter.next() else { return cycles };
            let second = Token { byte: second };
            break (second, 2);
        };
        *token.byte += 10;
        cycles += 1;
        cursor += used;
    }
    cycles
}

fn main() {
    let mut input = [2, 3, 4, 2, 5];
    assert_eq!(parse(&mut input), 3);
    assert_eq!(input, [2, 13, 14, 2, 15]);
}
