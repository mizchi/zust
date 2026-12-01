fn prefix(op: &&str) -> String {
    op[..op.len() - 1].to_string()
}

fn middle<'a>(s: &&&'a str) -> &'a str {
    &s[1..=2]
}

fn once<'a, 'b>(s: &'a &'b str, calls: &mut i32) -> &'a &'b str {
    *calls += 1;
    s
}

fn main() {
    let op = "+=";
    let text = "aéb";
    let mut calls = 0;
    println!("{} {} {}", prefix(&op), middle(&&text), &once(&text, &mut calls)[..1]);
    println!("{} {}", &(*text)[1..3], calls);
}
