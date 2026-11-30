// splitn with a predicate by name, its count holding a comma in a raw string: the pattern is the argument after the
// first comma outside any literal, so the callable helper is kept (#464 review). The only splitn here
fn main() {
    let sep = |c: char| c == ',';
    let w: Vec<&str> = "a,b,c".splitn(r#","#.len() + 1, sep).collect();
    println!("{:?}", w);
}
