// #512 review, round 3: the code point's binding shadows no name of the program's; `for` and `in` with any white space
fn main() {
    let __exr_cu = 7;
    let mut s = String::new();
    for c in 'a'..='b' {
        s.push(c);
        s.push_str(&__exr_cu.to_string());
        for d in 'x'..'z' {
            s.push(d);
        }
    }
    for
        e
        in
        'p'..='q' {
        s.push(e);
    }
    println!("{}", s);
}
