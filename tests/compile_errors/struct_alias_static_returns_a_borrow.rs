pub struct Opts<'k, T> {
    key: Option<&'k str>,
    ext: T,
}

pub type Simple = Opts<'static, ()>;

fn keep(x: &str) -> Simple {
    Opts { key: Some(x), ext: () }
}

fn main() {
    let s = String::from("a");
    let o = keep(&s);
    println!("{:?} {:?}", o.key, o.ext);
}
