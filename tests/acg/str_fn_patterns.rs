// str patterns that are functions of a char: std's char predicates (`char::is_numeric`), closures and fns, for
// split / trim_*_matches / find / rfind / contains / starts_with / ends_with / split_once / replace
fn digit(c: char) -> bool {
    c.is_ascii_digit()
}

fn main() {
    let s = "abc123def45";
    let parts: Vec<&str> = s.split(char::is_numeric).collect();
    println!("{:?}", parts);
    println!("{}", s.trim_start_matches(char::is_alphabetic));
    println!("{}", s.trim_end_matches(char::is_numeric));
    println!("{:?} {:?}", s.find(char::is_numeric), s.find(char::is_uppercase));
    println!("{:?} {:?}", s.rfind(char::is_alphabetic), s.rfind(|c: char| c == '1'));
    println!("{} {}", s.contains(char::is_whitespace), s.contains(char::is_lowercase));
    println!("{} {}", s.contains(|c: char| c.is_ascii_digit()), s.contains(|c: char| c == 'z'));
    println!("{} {}", s.contains(digit), "xyz".contains(digit));
    println!("{} {}", s.starts_with(char::is_alphabetic), s.ends_with(|c: char| c.is_ascii_digit()));
    println!("[{}]", "  x y \t".trim_matches(char::is_whitespace));
    println!("{:?} {:?}", s.split_once(char::is_numeric), "abc".split_once(digit));
    println!("{:?}", "née→1x".split_once(|c: char| !c.is_ascii()));
    println!("{} {}", s.replace(char::is_numeric, "#"), "a-b_c".replace(|c: char| !c.is_alphanumeric(), ""));
    let pick = |c: char| c == 'd' || c == '4';
    println!("{:?} {}", s.find(pick), s.contains(pick));
    println!("{:?}", s.char_indices().find(|(_, c)| c.is_numeric()));
    println!("{}", s.chars().filter(char::is_ascii_digit).count());
}
