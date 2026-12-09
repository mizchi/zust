// str::matches (of a str and a char), split_terminator with a str separator (and a char's), the matches! macro beside,
// match_indices / rsplit / splitn with a char pattern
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
    // (empty patterns match at each char boundary; split_terminator drops only an empty last piece, after the last
    // match, as std does)
    let em = "é".matches("").count();
    let ei: Vec<(usize, &str)> = "ab".match_indices("").collect();
    let ov: Vec<&str> = "aaa".split_terminator("aa").collect();
    let es: Vec<&str> = "a".split_terminator("").collect();
    let ee: Vec<&str> = "".split_terminator("").collect();
    let cm = "aba".matches /* a comment */ ("a").count();
    println!("{} {:?} {:?} {:?} {:?} {}", em, ei, ov, es, ee, cm);
    // (a char pattern is kept by value: the iterators outlive the call they are made in, and a loop's turn)
    let r = rsplit_by("x,y,é,z", 'é');
    let k = splitn_by("x,y,z", ',');
    let i = match_indices_of("abab", 'b');
    let t = matches_of("aXbX", 'X');
    println!("{}", deep(20));
    println!("{:?} {:?} {:?} {:?}", r.collect::<Vec<_>>(), k.collect::<Vec<_>>(), i.collect::<Vec<_>>(), t.count());
    let mut its = Vec::new();
    for c in ['a', 'b'] {
        its.push("aab".matches(c));
    }
    let first: Vec<&str> = its.remove(0).collect();
    println!("{:?}", first);
}

fn rsplit_by(s: &str, c: char) -> impl Iterator<Item = &str> + '_ {
    s.rsplit(c)
}

fn splitn_by(s: &str, c: char) -> impl Iterator<Item = &str> + '_ {
    s.splitn(2, c)
}

fn match_indices_of(s: &str, c: char) -> impl Iterator<Item = (usize, &str)> + '_ {
    s.match_indices(c)
}

fn matches_of(s: &str, c: char) -> impl Iterator<Item = &str> + '_ {
    s.matches(c)
}

// (a call deep enough to write over the stack below main's frame)
fn deep(n: u32) -> u32 {
    let a = [n; 64];
    if n == 0 { a[3] } else { deep(n - 1) + a[5] }
}
