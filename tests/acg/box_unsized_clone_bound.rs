// `Box<str>` / `Box<[T]>` are Clone and Default as bounds (clap_builder's ValueParserFactory for Box<str>)
fn need<T: Clone + Default + std::fmt::Debug>(t: T) -> (T, T) { (t.clone(), T::default()) }
fn main() {
    let b: Box<str> = "hey".into();
    println!("{:?}", need(b));
    let s: Box<[u8]> = vec![1, 2].into_boxed_slice();
    println!("{:?}", need(s));
}
