#[derive(Clone, PartialEq, Debug)]
struct W<T>(T);
fn main() {
    let w = W(3u8);
    let c = W::clone(&w);
    println!("{:?}", c);
}
