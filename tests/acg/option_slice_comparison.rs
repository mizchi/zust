fn main() {
    let text = "#[deny(foo)]".as_bytes();
    let tokens = vec![(0, 1), (1, 2), (2, 6), (7, 10)];
    let token = |i: usize| tokens.get(i).map(|&(start, end)| &text[start..end]);
    let found = (0..tokens.len()).any(|i| {
        token(i) == Some(b"#") && token(i + 1) == Some(b"[") && token(i + 2) == Some(b"deny")
    });
    println!("{} {} {} {}", found, token(3) != Some(b"fo"), token(3) == Some(b"foo"), token(4) == None);
}
