// closure and char-predicate str patterns in a program that never iterates a str itself: the helpers decode in place
fn main() {
    let s = "abc123é";
    println!("{}", s.contains(|c: char| c == '2'));
    println!("{:?} {:?}", s.find(char::is_numeric), s.rfind(char::is_alphabetic));
    println!("{}", s.replace(char::is_numeric, "."));
    println!("{:?}", s.split_once(char::is_numeric));
    println!("{} {}", s.trim_start_matches(char::is_alphabetic), s.trim_end_matches(|c: char| !c.is_ascii()));
}
