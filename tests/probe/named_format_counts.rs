fn main() {
    let w = 7;
    println!("[{:w$}]", 'x', w = 2 + 1);
    let preserved: u8 = w;
    let n = 2;
    println!(r#"[{:>w$.p$}]"#, "abcdef", w = 2 + n, p = n + 1);
    println!("{} {{:w$}}", preserved);
    let captured = 3;
    println!("[{:captured$}]", 'z');
}
