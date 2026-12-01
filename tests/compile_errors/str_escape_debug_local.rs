fn escaped() -> std::str::EscapeDebug<'static> {
    let s = String::from("local");
    s.escape_debug()
}

fn main() {
    println!("{}", escaped());
}
