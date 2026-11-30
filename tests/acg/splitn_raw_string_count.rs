// splitn with a closure, its count holding a raw string with a quote and a `)` in it: the scan for the call's end
// goes past the raw string, so the callable helper is kept (#464 review). The only splitn here, so nothing else keeps it
fn main() {
    let w: Vec<&str> = "a,b,c".splitn(r#"" )"#.len() - 2, |c: char| c == ',').collect();
    println!("{:?}", w);
}
