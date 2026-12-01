#[derive(PartialEq)]
struct S;

trait Other {
    fn eq(&self, _: &Self) -> bool { false }
}
impl Other for S {}

fn main() { println!("{}", S.eq(&S)); }
