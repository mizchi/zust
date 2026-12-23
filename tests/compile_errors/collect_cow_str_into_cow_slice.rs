use std::borrow::Cow;
fn main() {
    let words = vec!["a", "b"];
    let cows: Vec<Cow<[u8]>> = words.into_iter().map(|w| Cow::from(w)).collect();
    println!("{:?}", cows);
}
