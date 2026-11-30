// `s.get(0..1)` of a `&str` variable with no String in the program, and `splitn` with a predicate passed by
// name (a fn, a closure in a variable): the prelude keeps the helpers for both (#464 review)
fn is_comma(c: char) -> bool { c == ',' }
fn main() {
    let s: &str = "abc";
    let t = s.get(0..1);
    let u = s.get(1..9);
    let sep = |c: char| c == ';';
    let a: Vec<&str> = "a,b,c".splitn(2, is_comma).collect();
    let b: Vec<&str> = "x;y;z".splitn(2, sep).collect();
    let ok = t == Some("a") && u.is_none() && a.len() == 2 && a[1] == "b,c" && b.len() == 2 && b[0] == "x";
    std::process::exit(if ok { 0 } else { 1 });
}
