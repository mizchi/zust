fn main() {
    let mut letters = String::new();
    for c in '\u{61}'..='\u{63}' {
        letters.push(c);
    }
    println!("{}", letters);
    let start = '\u{d7fe}';
    let end = '\u{e000}';
    for c in { start }..end {
        println!("{:x}", c as u32);
    }
    for c in ({ start }..end).rev() {
        println!("{:x}", c as u32);
    }
}
