static WORDS: [u16; 3] = [2, 4, 6];
static ITEMS: [u8; 4] = [1, 2, 3, 4];
fn run(key: u8) -> usize {
    let (base, extra, count) = match key {
        0 => (&[] as &[_], &[] as &[_], 20),
        1 => (&WORDS[..], &ITEMS[..], 30),
        _ => (&WORDS[1..], &ITEMS[1..], 40),
    };
    base.len() + extra.len() * 10 + count as usize
}
fn main() {
    println!("{} {} {}", run(0), run(1), run(2));
}
