// str methods of a String the program never names (an env::args item) in a program that formats nothing (its
// `as_str`), the exit code the result
fn main() {
    let a = std::env::args().nth(0).unwrap();
    let t = a.trim();
    let n = t.len() > 0 && !a.contains('\n') && a.split(' ').count() > 0;
    std::process::exit(n as i32 + 1);
}
