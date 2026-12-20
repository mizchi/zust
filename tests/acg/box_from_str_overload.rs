struct Text(String);
impl From<Text> for Box<str> {
    fn from(value: Text) -> Self {
        Box::from(value.0.as_str())
    }
}
fn main() {
    let s = Box::<str>::from(Text(String::from("abc")));
    println!("{}", s);
}
