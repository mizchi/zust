#[derive(Debug)]
struct Named<'a>(&'a str);
#[derive(Debug)]
enum Func<'a> {
    Static(Named<'a>),
    Method(Named<'a>),
}
fn go(flag: bool) -> Func<'static> {
    let ctor = if flag { Func::Static } else { Func::Method };
    ctor(Named("test"))
}
fn main() {
    println!("{:?} {:?}", go(false), go(true))
}
