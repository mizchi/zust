// str::matches (of a str and a char), split_terminator with a str separator (and a char's), the matches! macro beside
fn main() {
    let v: Vec<&str> = "a::b::".split_terminator("::").collect();
    let e = "".split_terminator("::").count();
    let o: Vec<&str> = "::".split_terminator("::").collect();
    let p: Vec<&str> = "a::b".split_terminator("::").collect();
    let c: Vec<&str> = "a.b.".split_terminator('.').collect();
    let m: Vec<&str> = "xaxbxa".matches("xa").collect();
    let d = "a.b.c".matches('.').count();
    let s = String::from("aXbX");
    let n = s.matches("X").count();
    println!("{:?} {} {:?} {:?} {:?} {:?} {} {} {}", v, e, o, p, c, m, d, n, matches!(m.len(), 2));
}
