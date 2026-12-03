macro_rules! sv {
    ($($x:expr),+ $(,)?) => ({
        let mut vec = Vec::new();
        if false {
            $(vec.push($x);)*
            vec
        } else {
            std::vec![$($x,)+]
        }
    });
}
fn main() {
    let w: Vec<String> = sv!["a".to_string(), "b".to_string()];
    println!("{:?}", w);
}
