// str methods of a String in a program that formats nothing (their `as_str`), its exit code the result
fn main() {
    let s = String::from(" a b ");
    let n = s.trim().len() + s.split(' ').count() + s.contains("b") as usize + s.chars().filter(|c| *c == ' ').count();
    std::process::exit(n as i32);
}
