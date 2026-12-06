fn chars(bounds: &[u32]) -> impl Iterator<Item = char> + '_ {
    bounds.chunks(2)
        .flat_map(|pair| pair[0]..pair[1])
        .filter_map(char::from_u32)
}
fn main() {
    let result: String = chars(&[65, 68, 69, 70]).collect();
    println!("{result}");
}
