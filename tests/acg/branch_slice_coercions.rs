fn if_lengths(empty: bool, bytes: &[u8]) -> (usize, usize) {
    let left = if empty { &[] } else { bytes };
    let right = if empty { bytes } else { &[] };
    (left.len(), right.len())
}

fn match_lengths(choice: u8, bytes: &[u8]) -> usize {
    let result = match choice {
        0 => &[],
        1 => bytes,
        2 => &[7, 8, 9],
        _ => return 9,
    };
    result.len()
}

fn mutate(use_short: bool, short: &mut [u8; 2], long: &mut [u8]) -> usize {
    let selected = if use_short { short } else { long };
    selected[0] += 10;
    selected.len()
}

fn main() {
    let bytes = [1, 2];
    println!("{:?} {:?}", if_lengths(true, &bytes), if_lengths(false, &bytes));
    println!("{} {} {} {}", match_lengths(0, &bytes), match_lengths(1, &bytes), match_lengths(2, &bytes), match_lengths(3, &bytes));
    let mut short = [0, 1];
    let mut long = [2, 3, 4];
    println!("{} {}", mutate(true, &mut short, &mut long), mutate(false, &mut short, &mut long));
    println!("{} {}", short[0], long[0]);
}
