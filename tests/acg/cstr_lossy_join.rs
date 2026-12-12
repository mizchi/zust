fn main() {
    let joined = [c"a".to_string_lossy(), c"b".to_string_lossy()].join(",");
    println!("{joined}");
}
