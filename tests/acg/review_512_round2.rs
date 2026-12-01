// #512 review, round 2: a range of chars bound to variables, no literal next to `..` and no `char` written
fn main() {
    let lo = 'a';
    let hi = 'e';
    let mut s = String::new();
    for c in lo..=hi {
        s.push(c);
    }
    let (a, b) = ('\u{41}', '\x44');
    for c in a..b {
        s.push(c);
    }
    println!("{}", s);
}
