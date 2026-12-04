fn main() {
    let values = vec![Some(3u8), None];
    for Some(x) in values.iter().copied().filter(|v| v.is_some()) {
        println!("{x}");
    }
}
