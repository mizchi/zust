fn main() {
    let mut parts: Vec<&[u8]> = Vec::new();
    {
        let bytes = vec![1u8, 0, 2];
        parts.extend(bytes.split(|&byte| byte == 0));
    }
    println!("{}", parts[0][0]);
}
