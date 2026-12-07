// `Option::take` through a reference still holds what the Option holds: E0597 as in rustc
fn main() {
    let x;
    {
        let s = String::from("a");
        let mut o = Some(s.as_str());
        let r = &mut o;
        x = r.take();
    }
    println!("{:?}", x);
}
