pub struct Opts<'k, T> {
    key: Option<&'k str>,
    ext: T,
}

pub type Simple = Opts<'static, ()>;

fn store(v: &mut Vec<Simple>, o: Simple) {
    v.push(o);
}

fn main() {
    let mut v = vec![];
    let s = String::from("a");
    let o: Opts<'_, ()> = Opts { key: Some(&s), ext: () };
    store(&mut v, o);
    println!("{}", v.len());
}
